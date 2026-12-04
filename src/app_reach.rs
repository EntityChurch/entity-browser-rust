//! `app_reach` — an app's **declared network reach**, and the per-frame
//! content-security policy derived from what the person granted.
//!
//! The enforcement half of `PROPOSAL-APP-CONVENTION-APPLICATION` §7. The
//! declaration is format (theirs); **the enforcement point is ours and did not
//! exist** — `ANALYSIS-2026-10-19-APPS-ARE-THE-ONE-SLOT-WITH-NO-CONVENTION…` §3
//! named it as the one gap in the app tier that needs no ruling from anybody,
//! and this module is it.
//!
//! ## What the `sandbox` attribute cannot do, and why this is a second mechanism
//!
//! `crate::app_sandbox` is the trust-tier expression and it is *not* the thing
//! that governs the network. The `sandbox` attribute governs origin, scripts,
//! downloads, forms, popups and top-navigation. **It does not govern outbound
//! `fetch()`** — an opaque-origin frame can still reach any CORS-permitting
//! origin on the internet, and ours did. A content-security policy is the
//! mechanism that can, so there are two mechanisms and they are not
//! interchangeable.
//!
//! ## The floor is MEASURED, not chosen — and this is the part a declaration
//! ## cannot carry
//!
//! A policy derived only from the reach declaration breaks every app, because
//! the payload format is *one self-contained HTML document*. Measured over the
//! **37 apps `entity-apps`' catalog actually names** (`master` @ `d078c4ad`,
//! each `dist/{id}.html` for an `id` in `dist/index.json` — the artifact, not
//! the source, for the reason their own `[x-]` gate learned; `dist/` also holds
//! `index.html`, which is their preview shell and not an app):
//!
//! ⚠ **RE-MEASURED 2026-10-25 at master `8997239d`, built fresh — the
//! denominator is 41, not 37.** The 37 was a `dist/` on one machine built at an
//! older commit; `entity-apps` stopped committing `dist/` on 2026-09-21, so it
//! was reproducible from no tip of theirs. Every ratio below survived the
//! correction; two rows moved and the conclusion did not.
//!
//! | measured | bundles | what the policy therefore MUST grant |
//! |---|---|---|
//! | inline `<script>` | **41 / 41** | `script-src 'unsafe-inline'` |
//! | `<script src=…>` | 0 / 41 | — (so a nonce/hash list is *possible*; see below) |
//! | inline event handler (`onclick=`…) | **0 / 41** | no `'unsafe-hashes'` needed |
//! | `eval` / `new Function` | **0 / 41** | **no `'unsafe-eval'`** |
//! | `WebAssembly` | 3 / 41 (the v86 VMs) | `script-src 'wasm-unsafe-eval'` |
//! | `new Worker` | 3 / 41 (the same three) | `worker-src blob:` |
//! | `createObjectURL` | 38 / 41 | `img-src`/`media-src` `blob:` |
//! | inline `<style>` | 41 / 41 | `style-src 'unsafe-inline'` |
//! | real `@font-face` | **0 / 41** | `font-src 'none'` is safe |
//! | real nested `<iframe>` | **0 / 41** | `frame-src 'none'` is safe |
//! | real `<form>` | **0 / 41** | `form-action 'none'` is safe |
//! | any network API at all | **4 / 41** — `weather` · `world-weather` · `world-radio` · `iptv` | — the set this policy is *about* |
//!
//! ⚠ **One row needed a second look and that is why it is stated this way.** A
//! literal scan reports `1 / 37` for `eval`, in `odins-maze`, and the hit is a
//! **log string** (`'[boot] script eval ('`). Read before believed; the real
//! count is zero, and `'unsafe-eval'` is the token whose presence would make
//! the whole policy decorative.
//!
//! ⇒ **A reach-derived CSP is a NETWORK policy and cannot be a CODE policy.**
//! `script-src` is not derivable from reach at any granularity: 41 of 41 bundles
//! need `'unsafe-inline'` to run at all. What the policy buys is that an app
//! which did not declare an origin cannot contact one — which is exactly the
//! operator's isolation concern and is worth having on its own.
//!
//! ⚠ **Name the commit and BUILD IT, because `dist/` is not in their repo.**
//! The 2026-10-20 reading of this corpus was taken from an untracked local
//! `dist/` and was wrong in three ways at once: the denominator (37 for 41),
//! the membership (`world-weather` and `eterm` reported absent from a master
//! they were in), and the affected set (`alpine`/`kolibri`/`tinycore` named as
//! network users when they have no transport at all). `SOURCE_ROOTS` is
//! `("games", "apps")`, so `python3 build.py` at a named commit is the census;
//! **a `dist/` you did not just build is a census of your own disk.** And note
//! `build.py` rewrites `index.json` for every discovered app even when it
//! builds no bundles — so a declared count and a present count can differ
//! silently. `docs/agents/memory/method-how-we-measure.md`.
//!
//! **`'self'` is inert here and naming it would read as a grant.** A sandboxed
//! `srcdoc` frame has an **opaque** origin, so `'self'` matches nothing; every
//! local source has to be spelled (`data:`, `blob:`). The same trap as
//! `allow="screen-wake-lock"` without the `*` in `dom::games` — the obvious
//! spelling is the one that silently denies.
//!
//! **Two grants go to every app and the reason is not laziness.**
//! `'wasm-unsafe-eval'` and `worker-src blob:` are needed by three bundles and
//! **no declaration can say so** — `requires` (§2.1) is the field that could,
//! and it does not have the vocabulary yet. Neither widens network reach: a
//! worker and a wasm module inherit this frame's policy. Withholding them from
//! apps that did not ask would need the `requires` entry first, which is on the
//! list routed to arch.
//!
//! ## What is NOT enforced here, and must not be read as enforced
//!
//! - **`links` is not a CSP directive.** "May open an outside page in a new
//!   browsing context" is the `sandbox` attribute's `allow-popups`, a different
//!   mechanism in a different module — and a `<meta>`-delivered policy may not
//!   carry `sandbox`, `frame-ancestors` or `report-uri` at all. Our tiers grant
//!   no popup token, so `links` is denied today by structure rather than by this
//!   policy, and granting it would be an `app_sandbox` change.
//! - **Inheritance, and it is MEASURED.** A `srcdoc` document is a local-scheme
//!   document and **inherits the embedder's policy**, so the effective policy is
//!   the intersection of this one with our own page's. Firefox 149 and Chrome
//!   both block a frame's *granted* origin when the page says
//!   `connect-src 'none'`, and both also take `WebAssembly.compile` down with it
//!   (`script-src blocked wasm-eval`) because the page's policy does not carry
//!   `'wasm-unsafe-eval'`. ⇒ **a page-level CSP is a change to every app's reach
//!   and to the three VM apps, and neither failure would point at the page.**
//!
//!   ⛔⛔ **THE BROWSER EMITS NONE. THE DESKTOP SHELL HAS SHIPPED ONE ALL
//!   ALONG, and this paragraph used to say "our page emits none today" on the
//!   strength of a grep of `index.html`.** `src-tauri/tauri.conf.json`'s
//!   `app.security.csp` is a page policy delivered as a header by the WebView,
//!   it predates this module, and it is not in `index.html` — so the one
//!   delivery where the prediction had already come true is the one the grep
//!   could not see. **The scope of a search is part of the claim** (AP68).
//!
//!   Measured 2026-11-01, Firefox 149, floor-policed frame under that exact
//!   page policy — **six capabilities this floor grants were revoked on the
//!   desktop and nowhere else**: `blob:` script, `blob:` worker, a `blob:`
//!   AudioWorklet module, `blob:` images, `blob:` `fetch`, and `data:`/`blob:`
//!   media (the shell named no `media-src`, so media fell back to
//!   `default-src 'self'`, which is inert in an opaque origin — *everything*).
//!   That is 38/41 bundles (`createObjectURL`), every audio app in the corpus
//!   (the SDK's recorder worklet is a blob module) and all three VM apps
//!   (`new Worker`) degraded **only in the desktop app**, silently, with
//!   nothing in any app pointing at the shell.
//!
//!   ⇒ Repaired by widening the shell policy to carry the floor's local
//!   sources, and held by two enforcement points, because one end is a JSON
//!   file no compiler reads:
//!   [`the_desktop_shells_page_policy_does_not_narrow_the_app_floor`](tests)
//!   (native, parses the shipped conf) and the probe's **S6** (a real engine,
//!   the shell's own string). ⚠ **Any deployer who fronts the SPA with a page
//!   CSP — a CDN, a reverse proxy, an `_headers` file — re-creates this for the
//!   browser, and we cannot gate theirs.** What we can do is not be the ones
//!   who did it.
//! - **Whether the policy is honoured is not this module's claim — it is the
//!   probe's**, and the probe has run. `tools/e2e/csp-probe/` measures it in
//!   Firefox 149 and Chrome, per element kind, against a control arm that proves
//!   an *unpoliced* frame reaches the same origin. Re-run it when this
//!   derivation changes: `make e2e-grid GRID_PORT=4455 && make csp-probe
//!   WEBDRIVER=http://localhost:4455`.

use std::fmt::Write as _;

/// The origins granted for one element kind — `PROPOSAL-APP-CONVENTION-APPLICATION`
/// §7's `origins = [+ origin] / "any"`.
///
/// `Any` is **a value, not an omission**: an app whose origins are its data
/// (world-radio plays ~62,000 broadcasters out of a bundled dataset) declares
/// it, and a host can show it and refuse the class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origins {
    /// Any network origin — `"any"` in the declaration, `*` in the policy.
    Any,
    /// Exactly these normalized origins. Never empty: an empty list is the
    /// same fact as an absent kind and is decoded as absent.
    Listed(Vec<String>),
}

/// What an app declared, or what the person granted — the same type, because
/// a grant is a subset of a declaration and §7's *"reach may be granted in
/// part, kind by kind"* makes them the same shape.
///
/// **Per element kind, because enforcement is per kind.** A policy derived only
/// from `connect` leaves image and media traffic ungoverned — which is not
/// theoretical here: `weather`'s single `SOURCES` table feeds **both** `fetch`
/// (`connect-src`) and `img.src` tile loads (`img-src`), measured in
/// `apps/weather/weather.js` (feeds at `url:` → fetch; `BASEMAP_TILES` /
/// `GIBS_TILES` → `sdk/map.js`'s `img.src`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// Programmatic requests and sockets (`fetch`, `XMLHttpRequest`,
    /// `WebSocket`, `EventSource`).
    pub connect: Option<Origins>,
    /// `<audio>` and `<video>`.
    pub media: Option<Origins>,
    /// Images, including every tile layer.
    pub image: Option<Origins>,
    /// May open an outside page in a new browsing context. **Not enforced by
    /// the policy** — see the module doc.
    pub links: bool,
}

impl Reach {
    /// The posture an app with no declaration runs at: no network of any kind.
    /// **This is the default and the reason the module exists.**
    pub const DENY: Self = Self { connect: None, media: None, image: None, links: false };

    /// Does this reach ask for any network at all? The one predicate a
    /// disclosure surface needs before it decides whether to say anything.
    pub fn is_offline(&self) -> bool {
        self.connect.is_none() && self.media.is_none() && self.image.is_none()
    }

    /// Every distinct origin named across all three kinds, in display order,
    /// for a launcher that wants to say *what this app will reach*. `Any` in
    /// any kind is reported by [`Self::names_any`], not here.
    pub fn listed_origins(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for kind in [&self.connect, &self.image, &self.media] {
            if let Some(Origins::Listed(list)) = kind {
                for o in list {
                    if !out.contains(&o.as_str()) {
                        out.push(o.as_str());
                    }
                }
            }
        }
        out
    }

    /// Whether any kind was granted `"any"` — the thing a disclosure surface
    /// must say in words rather than by listing nothing.
    pub fn names_any(&self) -> bool {
        [&self.connect, &self.media, &self.image]
            .iter()
            .any(|k| matches!(k, Some(Origins::Any)))
    }
}

/// Why an origin was refused. **A refusal, never a normalization** — `§7`'s
/// comparison rules are a MUST on the *reader*, and rewriting a publisher's
/// malformed origin into a different one we then enforce is how a policy ends
/// up granting something nobody wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginError {
    /// Not `scheme "://" host [":" port]`.
    Malformed,
    /// A scheme other than http/https/ws/wss.
    Scheme,
    /// A path, query or fragment — §7 says *no path*.
    HasPath,
    /// A `*` anywhere inside. §7: *no wildcard inside*. `"any"` is the only
    /// way to say "everything", and it is a separate value.
    Wildcard,
    /// A non-ASCII host. **We refuse rather than convert**: §7 requires the
    /// A-label form, this crate has no IDNA implementation, and a host that
    /// lowercases a Unicode label and calls it normalized would compare
    /// unequal to the browser's own A-label and silently deny.
    NonAscii,
    /// An empty or malformed port.
    Port,
}

/// Normalize one declared origin per §7: scheme and host lowercased, a default
/// port removed, nothing else accepted.
///
/// `ws`/`wss` are origins in their own right (§7) and the VM apps use them —
/// v86's network adapter opens `new WebSocket(url)` against a relay the person
/// types at run time (`alpine`, `kolibri`, `tinycore`, measured in their
/// shipped bundles). That is the case a static declaration can only express as
/// `"any"`, and it is on the list routed to arch.
pub fn normalize_origin(raw: &str) -> Result<String, OriginError> {
    let raw = raw.trim();
    if raw.contains('*') {
        return Err(OriginError::Wildcard);
    }
    if !raw.is_ascii() {
        return Err(OriginError::NonAscii);
    }
    let (scheme, rest) = raw.split_once("://").ok_or(OriginError::Malformed)?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" | "ws" => "80",
        "https" | "wss" => "443",
        _ => return Err(OriginError::Scheme),
    };
    if rest.contains('/') || rest.contains('?') || rest.contains('#') {
        return Err(OriginError::HasPath);
    }
    if rest.contains('@') {
        return Err(OriginError::Malformed);
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    let host = host.to_ascii_lowercase();
    // Every label must be a real LDH label: non-empty, ≤63 bytes, and neither
    // starting nor ending in a hyphen. Without the hyphen rule `https://xn--`
    // and `https://x.` are accepted and then match nothing in any browser —
    // a grant that reads as one and denies in fact, which is the failure mode
    // this whole module is about.
    if host.is_empty()
        || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || host.split('.').any(|l| {
            l.is_empty() || l.len() > 63 || l.starts_with('-') || l.ends_with('-')
        })
    {
        return Err(OriginError::Malformed);
    }
    match port {
        None => Ok(format!("{scheme}://{host}")),
        Some(p) => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(OriginError::Port);
            }
            if p == default_port {
                Ok(format!("{scheme}://{host}"))
            } else {
                Ok(format!("{scheme}://{host}:{p}"))
            }
        }
    }
}

/// The directives the **payload format** forces, independent of any grant.
/// Spelled once, here, so the measurement in the module doc has exactly one
/// consumer and a change to it is a change to a visible constant.
const FLOOR: &[(&str, &str)] = &[
    // Nothing is ambient (R5). Every directive below is an exception to this
    // line, and a directive we forgot falls back to it rather than to open.
    ("default-src", "'none'"),
    // 37/37 bundles are inline script; 0/37 use `eval`, so NO `'unsafe-eval'`.
    // `'wasm-unsafe-eval'` and `blob:` are the two the three VM bundles need
    // and no field can declare — see the module doc.
    ("script-src", "'unsafe-inline' 'wasm-unsafe-eval' blob:"),
    ("style-src", "'unsafe-inline'"),
    ("worker-src", "blob:"),
    // Measured zero across 37 bundles, so these are real denials and not
    // guesses: the first app that needs one will say so in a bug, and the
    // answer will be a declaration rather than widening the floor.
    ("font-src", "'none'"),
    ("frame-src", "'none'"),
    ("object-src", "'none'"),
    ("form-action", "'none'"),
    ("base-uri", "'none'"),
];

/// The three kinds that carry granted origins, in policy order.
const KINDS: &[&str] = &["connect-src", "img-src", "media-src"];

/// Local sources granted to every kind: a bundle's own generated bytes.
/// `34/37` bundles call `createObjectURL`, and **`'self'` is not available** —
/// an opaque origin matches nothing.
const LOCAL: &str = "data: blob:";

/// Derive the per-frame policy from what the person **granted** (§7:
/// *"built from what was granted"*, never from what was declared).
///
/// Deterministic order and single spaces, so the string is a gate-able value.
pub fn csp_for(granted: &Reach) -> String {
    let mut out = String::new();
    for (name, value) in FLOOR {
        let _ = write!(out, "{name} {value}; ");
    }
    for (i, kind) in KINDS.iter().enumerate() {
        let origins = match i {
            0 => &granted.connect,
            1 => &granted.image,
            _ => &granted.media,
        };
        let _ = write!(out, "{kind} {LOCAL}");
        match origins {
            // `*` is the policy spelling of `"any"`. It covers network schemes
            // and NOT `data:`/`blob:`, which is why LOCAL is still spelled.
            Some(Origins::Any) => out.push_str(" *"),
            Some(Origins::Listed(list)) => {
                for o in list {
                    out.push(' ');
                    out.push_str(o);
                }
            }
            None => {}
        }
        out.push(';');
        if i + 1 < KINDS.len() {
            out.push(' ');
        }
    }
    out
}

/// Insert a derived policy into a bundle as the first thing in its head that is
/// not the charset declaration.
///
/// **Why not simply prepend.** Two measured constraints:
///
/// 1. **`<meta charset>` must stay inside the document's first 1024 bytes** or
///    the browser sniffs the encoding instead. A policy naming 19 origins
///    (`weather`) is ~600 bytes, which is enough to push a charset declaration
///    out of the window on a bundle whose head is already busy. So the policy
///    goes **after** the charset meta when there is one.
/// 2. **It must precede everything that can fetch.** A `<meta http-equiv>`
///    policy governs only what is parsed after it. Gated by
///    [`the_policy_precedes_every_script_in_every_shipped_head_shape`](tests).
///
/// **Both shipped head shapes are handled, and there are exactly two** (37
/// bundles at `entity-apps` `d078c4ad`): 35 open
/// `<!doctype html><html><head><meta charset>`, and the three v86 VM bundles
/// have **no `<html>` and no `<head>` tag at all** — `<!doctype html>` straight
/// into `<meta charset>`. A function that only knew about `<head>` would have
/// silently left those three unpoliced, which is the whole app class that
/// opens WebSockets.
pub fn with_policy(html: &str, policy: &str) -> String {
    let tag = format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">", policy);
    // After the charset meta if one appears before the first script; else as
    // early as the document's shape allows.
    let lower = html.to_ascii_lowercase();
    let first_script = lower.find("<script").unwrap_or(lower.len());
    let at = match lower.find("<meta charset") {
        Some(i) if i < first_script => lower[i..].find('>').map(|j| i + j + 1),
        _ => None,
    }
    .or_else(|| lower.find("<head").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)))
    .or_else(|| lower.find("<html").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)))
    .or_else(|| lower.find("<!doctype").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)))
    .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + tag.len() + 1);
    out.push_str(&html[..at]);
    out.push_str(&tag);
    out.push_str(&html[at..]);
    out
}

/// The document a tier actually hands the frame, policed where that is
/// possible.
///
/// **Only an inlined document can carry a `<meta>` policy, and the asymmetry is
/// structural rather than an omission.** A policy delivered as `<meta
/// http-equiv>` is part of the document, so it can be injected into a bundle we
/// are already inlining. [`AppDelivery::Src`] serves a URL from our own origin,
/// where the document is a file on disk and the only enforcement point is an
/// HTTP response header — which belongs to whatever server the deployer runs
/// (`make serve`, the desktop app server, a CDN), not to this code. So the
/// `Src` tier keeps the policy of the page that serves it, which today is none.
///
/// That matters beyond our own L5 payload: **any payload kind delivered by URL
/// rather than by value cannot be policed by the host that runs it**, which is
/// the thing §7's *"enforcement is the host's, per payload kind"* does not yet
/// say out loud.
pub fn policed_document(
    delivery: &crate::app_sandbox::AppDelivery,
    bundle_html: &str,
    granted: &Reach,
) -> String {
    match delivery {
        crate::app_sandbox::AppDelivery::Srcdoc => with_policy(bundle_html, &csp_for(granted)),
        // Not "policy omitted" — there is no carrier at this tier. Returning
        // the bytes unchanged is the honest result, and the caller does not use
        // it (a `Src` frame takes a URL), so this is the statement a gate reads.
        crate::app_sandbox::AppDelivery::Src(_) => bundle_html.to_string(),
    }
}

/// Decode §7's `reach` map from a catalog entry's CBOR value.
///
/// **Lossy by design, like every other decoder in `apps::format`:** the catalog
/// is untrusted input, and a malformed kind is dropped rather than failing the
/// entry — the other apps in the catalog still run, and an app whose origin was
/// mistyped gets a denial it can see rather than a catalog that will not load.
/// A dropped origin is a **narrowing**, which is the safe direction.
pub fn decode(v: &ciborium::Value) -> Option<Reach> {
    let map = v.as_map()?;
    let mut r = Reach::DENY;
    for (k, val) in map {
        match k.as_text() {
            Some("connect") => r.connect = decode_origins(val),
            Some("media") => r.media = decode_origins(val),
            Some("image") => r.image = decode_origins(val),
            Some("links") => r.links = val.as_bool().unwrap_or(false),
            _ => {}
        }
    }
    Some(r)
}

fn decode_origins(v: &ciborium::Value) -> Option<Origins> {
    if v.as_text() == Some("any") {
        return Some(Origins::Any);
    }
    let arr = v.as_array()?;
    let mut out: Vec<String> = Vec::new();
    for item in arr {
        if let Some(o) = item.as_text().and_then(|s| normalize_origin(s).ok()) {
            if !out.contains(&o) {
                out.push(o);
            }
        }
    }
    // An empty list is the same fact as an absent kind — one spelling, so a
    // policy cannot differ between two encodings of "no network here".
    (!out.is_empty()).then_some(Origins::Listed(out))
}

/// Encode a reach back to CBOR, for the ingest → catalog leg. Fixed key order
/// and omitted-when-absent, so a catalog whose apps declare nothing encodes
/// byte-identically to one written before the key existed.
pub fn encode(r: &Reach) -> entity_ecf::Value {
    let mut fields = Vec::new();
    for (name, kind) in [("connect", &r.connect), ("media", &r.media), ("image", &r.image)] {
        match kind {
            Some(Origins::Any) => {
                fields.push((entity_ecf::Value::Text(name.into()), entity_ecf::text("any")))
            }
            Some(Origins::Listed(list)) => fields.push((
                entity_ecf::Value::Text(name.into()),
                entity_ecf::Value::Array(list.iter().map(entity_ecf::text).collect()),
            )),
            None => {}
        }
    }
    if r.links {
        fields.push((entity_ecf::Value::Text("links".into()), entity_ecf::Value::Bool(true)));
    }
    entity_ecf::Value::Map(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(v: &[&str]) -> Option<Origins> {
        Some(Origins::Listed(v.iter().map(|s| s.to_string()).collect()))
    }

    /// **The defect this module exists for.** An app that declared nothing must
    /// not be able to contact anything, in any of the three kinds. This is the
    /// assertion that would have to be deliberately deleted.
    #[test]
    fn an_app_that_declared_nothing_reaches_no_network_in_any_kind() {
        let p = csp_for(&Reach::DENY);
        for kind in ["connect-src", "img-src", "media-src"] {
            let d = directive(&p, kind);
            assert_eq!(
                d, LOCAL,
                "{kind} grants a network source to an app that declared none: {d:?}"
            );
        }
        assert!(p.starts_with("default-src 'none';"), "{p}");
    }

    /// A policy derived from `connect` alone is the specific hole §7 names, and
    /// the one our corpus actually contains: `weather`'s one origin table feeds
    /// both `fetch` and tile `img.src`.
    #[test]
    fn a_grant_in_one_kind_does_not_leak_into_another() {
        let r = Reach { connect: listed(&["https://api.weather.gov"]), ..Reach::DENY };
        let p = csp_for(&r);
        assert!(directive(&p, "connect-src").contains("https://api.weather.gov"));
        assert_eq!(directive(&p, "img-src"), LOCAL, "{p}");
        assert_eq!(directive(&p, "media-src"), LOCAL, "{p}");
    }

    /// `media: "any"` is world-radio's real case — ~62,000 broadcaster hosts
    /// out of a bundled dataset. It must grant media and **must not** grant a
    /// programmatic request, which is APP-6 of the draft's own check list.
    #[test]
    fn any_in_one_kind_is_that_kind_only() {
        let r = Reach { media: Some(Origins::Any), ..Reach::DENY };
        let p = csp_for(&r);
        assert!(directive(&p, "media-src").split(' ').any(|t| t == "*"), "{p}");
        assert!(!directive(&p, "connect-src").split(' ').any(|t| t == "*"), "{p}");
        assert!(!directive(&p, "img-src").split(' ').any(|t| t == "*"), "{p}");
    }

    /// The floor is what lets the payload format run at all. Each of these was
    /// measured over the 37 catalogued bundles; the inverse assertion is the one
    /// that matters — **no `'unsafe-eval'`**, because 0/37 need it and it is
    /// the token that would make the policy decorative.
    #[test]
    fn the_floor_grants_what_the_single_file_format_needs_and_nothing_more() {
        let p = csp_for(&Reach::DENY);
        let script = directive(&p, "script-src");
        assert!(script.contains("'unsafe-inline'"), "37/37 bundles are inline script: {script}");
        assert!(script.contains("'wasm-unsafe-eval'"), "the three v86 bundles: {script}");
        assert!(
            !script.contains("'unsafe-eval'") || script.contains("'wasm-unsafe-eval'"),
            "{script}"
        );
        assert!(
            !script.split(' ').any(|t| t == "'unsafe-eval'"),
            "0/37 bundles use eval or new Function — this token buys nothing and costs the \
             whole argument: {script}"
        );
        assert_eq!(directive(&p, "font-src"), "'none'");
        assert_eq!(directive(&p, "frame-src"), "'none'");
        assert_eq!(directive(&p, "form-action"), "'none'");
        assert_eq!(directive(&p, "object-src"), "'none'");
        assert_eq!(directive(&p, "base-uri"), "'none'");
    }

    /// `'self'` is inert in an opaque origin, so naming it would be a grant
    /// that reads as one and denies in fact — the `allow="screen-wake-lock"`
    /// trap, one mechanism over.
    #[test]
    fn the_policy_never_names_self_because_an_opaque_origin_has_none() {
        let r = Reach { connect: Some(Origins::Any), image: listed(&["https://x.test"]), ..Reach::DENY };
        let p = csp_for(&r);
        assert!(!p.contains("'self'"), "{p}");
    }

    #[test]
    fn origins_normalize_per_section_7() {
        assert_eq!(normalize_origin("HTTPS://API.Weather.GOV").unwrap(), "https://api.weather.gov");
        assert_eq!(normalize_origin("https://x.test:443").unwrap(), "https://x.test");
        assert_eq!(normalize_origin("http://x.test:80").unwrap(), "http://x.test");
        assert_eq!(normalize_origin("http://x.test:8080").unwrap(), "http://x.test:8080");
        assert_eq!(normalize_origin("wss://relay.test").unwrap(), "wss://relay.test");
        assert_eq!(normalize_origin("WS://Relay.test:80").unwrap(), "ws://relay.test");
    }

    /// Every refusal is a *refusal*. A host that normalized `https://x/*` into
    /// `https://x` would enforce a grant the publisher did not write, and a
    /// host that lowercased a Unicode host would deny what it thinks it allows.
    #[test]
    fn a_malformed_origin_is_refused_and_never_rewritten() {
        use OriginError::*;
        for (raw, want) in [
            ("https://x.test/path", HasPath),
            ("https://x.test/", HasPath),
            ("https://*.x.test", Wildcard),
            ("https://x.test?q=1", HasPath),
            ("ftp://x.test", Scheme),
            ("x.test", Malformed),
            ("https://", Malformed),
            ("https://x.test:", Port),
            ("https://x.test:abc", Port),
            // A label that ends in a hyphen, and a trailing empty label: both
            // parse and both match nothing in any browser.
            ("https://xn--", Malformed),
            ("https://x.test.", Malformed),
            ("https://-x.test", Malformed),
            ("https://ünicode.test", NonAscii),
            ("https://user@x.test", Malformed),
        ] {
            assert_eq!(normalize_origin(raw), Err(want), "{raw}");
        }
        // `xn--p1ai` is already an A-label and passes — the refusal above is of
        // an empty label, not of punycode.
        assert_eq!(normalize_origin("https://xn--p1ai.test").unwrap(), "https://xn--p1ai.test");
    }

    /// Both shipped head shapes, and the three-bundle one is the one a naive
    /// injector misses — it is also the only class that opens a WebSocket.
    #[test]
    fn the_policy_precedes_every_script_in_every_shipped_head_shape() {
        let cases = [
            // 34/37: doctype → html → head → charset
            "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>T</title>\n  <script>go()</script>\n",
            // 3/37 (alpine, kolibri, tinycore): no <html>, no <head>
            "<!doctype html>\n<meta charset=\"utf-8\">\n<script>go()</script>\n",
            // defensive: no doctype at all
            "<meta charset=\"utf-8\"><script>go()</script>",
            "<script>go()</script>",
        ];
        for html in cases {
            let out = with_policy(html, "default-src 'none';");
            let at = out.find("http-equiv").expect("policy not inserted");
            let script = out.find("<script").unwrap_or(out.len());
            assert!(at < script, "policy lands AFTER the first script:\n{out}");
            // The charset declaration, when there is one, keeps its place at
            // the front — the policy goes after it, not before.
            if let Some(cs) = out.find("<meta charset") {
                assert!(cs < at, "the policy displaced the charset declaration:\n{out}");
                assert!(cs < 1024, "charset pushed out of the sniffing window:\n{out}");
            }
        }
    }

    /// The injection must not corrupt the document it policies.
    #[test]
    fn injection_preserves_the_bundle_byte_for_byte_around_the_tag() {
        let html = "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>x</title></head><body>b</body></html>";
        let out = with_policy(html, "default-src 'none';");
        let stripped: String = {
            let i = out.find("<meta http-equiv").unwrap();
            let j = out[i..].find('>').unwrap() + i + 1;
            format!("{}{}", &out[..i], &out[j..])
        };
        assert_eq!(stripped, html);
    }

    /// **The two-file contract with the browser probe, and the compiler holds
    /// one end of it.** `tools/e2e/csp-probe/probe.py` measures whether an
    /// engine actually enforces this policy in a sandboxed `srcdoc` frame; it
    /// cannot call into Rust, so it reads the policy from a pinned file. A
    /// change to `csp_for` that forgets that file leaves a probe measuring a
    /// policy nobody ships — green, and about nothing. Same shape as the
    /// routing mirror and the frame wedge, except this one is `include_str!`,
    /// so the link is checked rather than grepped.
    #[test]
    fn the_probes_pinned_policy_is_the_one_the_product_derives() {
        let pinned = include_str!("../tools/e2e/csp-probe/policy-deny.txt").trim();
        assert_eq!(
            csp_for(&Reach::DENY),
            pinned,
            "the derived default policy and the probe's pinned copy have drifted — \
             update tools/e2e/csp-probe/policy-deny.txt in this commit"
        );
        // …and the one transformation the probe performs on it, for the
        // granted-origin scenario. If this stops holding, the probe's S2 is
        // measuring a policy `csp_for` would never emit.
        let granted = Reach { connect: listed(&["http://127.0.0.1:8702"]), ..Reach::DENY };
        assert_eq!(
            csp_for(&granted),
            pinned.replace(
                "connect-src data: blob:;",
                "connect-src data: blob: http://127.0.0.1:8702;"
            ),
            "the probe splices a granted origin into the pinned policy; csp_for no longer \
             agrees with that splice"
        );
    }

    /// The tier that inlines its payload gets the policy; the tier that serves
    /// one from a URL has no carrier for it. A future payload kind delivered by
    /// URL inherits that limit, which is why this is a gate and not a comment.
    #[test]
    fn only_the_inlined_tier_can_carry_a_policy() {
        use crate::app_sandbox::AppDelivery;
        let html = "<!doctype html>\n<html><head><meta charset=\"utf-8\"></head><body>b</body></html>";
        let inlined = policed_document(&AppDelivery::Srcdoc, html, &Reach::DENY);
        assert!(inlined.contains("Content-Security-Policy"), "{inlined}");
        assert!(inlined.contains("default-src 'none'"), "{inlined}");

        let served = policed_document(&AppDelivery::Src("index.html?app-host=x".into()), html, &Reach::DENY);
        assert_eq!(
            served, html,
            "a served document gained a policy it cannot carry — if this ever becomes \
             possible it is an HTTP header, and the deployer's server owns it"
        );
    }

    /// Decode is lossy in the narrowing direction only: a bad origin is
    /// dropped, and a kind that ends up empty is absent rather than present
    /// and empty (one spelling per fact).
    #[test]
    fn a_bad_origin_narrows_and_never_widens() {
        let v = ciborium::Value::Map(vec![
            (
                ciborium::Value::Text("connect".into()),
                ciborium::Value::Array(vec![
                    ciborium::Value::Text("https://ok.test".into()),
                    ciborium::Value::Text("https://*.bad.test".into()),
                    ciborium::Value::Integer(7.into()),
                    ciborium::Value::Text("https://ok.test:443".into()), // dedups to the first
                ]),
            ),
            (
                ciborium::Value::Text("image".into()),
                ciborium::Value::Array(vec![ciborium::Value::Text("nonsense".into())]),
            ),
            (ciborium::Value::Text("media".into()), ciborium::Value::Text("any".into())),
        ]);
        let r = decode(&v).unwrap();
        assert_eq!(r.connect, listed(&["https://ok.test"]));
        assert_eq!(r.image, None, "a kind whose every origin was refused is ABSENT, not empty");
        assert_eq!(r.media, Some(Origins::Any));
        assert!(!r.links);
    }

    #[test]
    fn reach_round_trips_through_the_catalog_encoding() {
        let r = Reach {
            connect: listed(&["https://api.weather.gov", "https://api.open-meteo.com"]),
            image: listed(&["https://gibs.earthdata.nasa.gov"]),
            media: Some(Origins::Any),
            links: true,
        };
        let bytes = entity_ecf::to_ecf(&encode(&r));
        let v: ciborium::Value = ciborium::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(decode(&v).unwrap(), r);
    }

    /// An app that declares nothing must encode to an empty map, so an
    /// `AppEntry` that never opted in can be omitted entirely upstream and the
    /// catalog bytes do not churn.
    #[test]
    fn a_denying_reach_encodes_to_nothing() {
        assert_eq!(encode(&Reach::DENY), entity_ecf::Value::Map(Vec::new()));
        assert!(Reach::DENY.is_offline());
        assert!(!Reach::DENY.names_any());
        assert!(Reach::DENY.listed_origins().is_empty());
    }

    /// What a disclosure surface reads. `weather`'s real shape: origins in two
    /// kinds, deduplicated across them, plus the `any` flag said in words.
    #[test]
    fn disclosure_reads_the_union_and_the_any_flag_separately() {
        let r = Reach {
            connect: listed(&["https://api.weather.gov", "https://gibs.earthdata.nasa.gov"]),
            image: listed(&["https://gibs.earthdata.nasa.gov"]),
            media: Some(Origins::Any),
            links: false,
        };
        assert_eq!(
            r.listed_origins(),
            vec!["https://api.weather.gov", "https://gibs.earthdata.nasa.gov"]
        );
        assert!(r.names_any());
        assert!(!r.is_offline());
    }

    /// **The desktop shell's page policy, measured against this floor — and it
    /// is a two-file contract where one end is JSON no compiler reads.**
    ///
    /// A `srcdoc` app frame inherits the embedding page's policy, so the rules an
    /// app actually runs under are the intersection. The browser delivery emits
    /// no page policy; the desktop shell does
    /// (`src-tauri/tauri.conf.json` → `app.security.csp`, a header the WebView
    /// sends), and until 2026-11-01 it was **narrower than the floor in six
    /// capabilities** — `blob:` script, worker, AudioWorklet, image and `fetch`,
    /// plus all media, because it named no `media-src` at all and
    /// `default-src 'self'` is inert in an opaque origin. The module doc has the
    /// measurement and the blast radius.
    ///
    /// The requirements are **read out of `csp_for`**, never restated: widen the
    /// floor and this gate asks the shell for the new source on its own.
    /// ⚠ It cannot prove an engine behaves this way — that is the probe's job
    /// (`tools/e2e/csp-probe`, scenario **S6**, which reads the same string out
    /// of the same file). This one proves the two policies are compatible,
    /// cheaply, on every `make test`.
    #[test]
    fn the_desktop_shells_page_policy_does_not_narrow_the_app_floor() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../src-tauri/tauri.conf.json"))
                .expect("src-tauri/tauri.conf.json does not parse");
        let page = conf["app"]["security"]["csp"].as_str().expect(
            "app.security.csp is gone from src-tauri/tauri.conf.json — if the shell has \
             stopped sending a page policy then this gate is moot and should be deleted \
             deliberately, in the commit that stops it",
        );
        let floor = csp_for(&Reach::DENY);

        // Every local source the floor grants must survive the intersection.
        // `'none'` is a denial and grants nothing, so it is not a requirement.
        for kind in ["script-src", "style-src", "worker-src", "connect-src", "img-src", "media-src"]
        {
            for token in directive(&floor, kind).split_whitespace() {
                if token == "'none'" {
                    continue;
                }
                assert!(
                    page_allows(page, kind, token),
                    "the desktop shell's page policy does not allow {token} for {kind}, but the \
                     app floor grants it — a srcdoc frame inherits the page policy, so this is \
                     silently revoked in the desktop app and nowhere else.\n  floor: {floor}\n  \
                     shell: {page}\n  shell's effective {kind}: {:?}",
                    effective_directive(page, kind)
                );
            }
        }

        // And the grantable kinds must keep the schemes a GRANT can name
        // (`normalize_origin` accepts http/https/ws/wss), or a grant the person
        // made reads as one and denies in fact on the desktop only.
        for kind in KINDS {
            let mut want: Vec<&str> = vec!["http:", "https:"];
            if *kind == "connect-src" {
                want.extend(["ws:", "wss:"]);
            }
            for token in want {
                assert!(
                    page_allows(page, kind, token),
                    "the desktop shell's page policy does not allow {token} for {kind}: an app \
                     granted a {token} origin would be denied in the desktop app only.\n  \
                     shell: {page}"
                );
            }
        }
    }

    /// Whether a policy string allows `token` for `name`, following CSP's
    /// fallback chain. `'self'` is deliberately never treated as satisfying
    /// anything: in an opaque-origin frame it matches nothing (the trap the
    /// module doc opens with), so counting it would make this gate agree with a
    /// policy that denies in fact.
    fn page_allows(policy: &str, name: &str, token: &str) -> bool {
        let Some(value) = effective_directive(policy, name) else {
            // No directive and no fallback: nothing constrains this kind.
            return true;
        };
        let allowed = value.split_whitespace().any(|t| t == token);
        // `*` covers network schemes and NOT `data:`/`blob:` — the same
        // distinction `csp_for` spells `LOCAL` for.
        let starred = value.split_whitespace().any(|t| t == "*")
            && matches!(token, "http:" | "https:" | "ws:" | "wss:");
        allowed || starred
    }

    /// A directive's value, or the value of the first directive it falls back
    /// to (CSP 3 §6.1). `None` = nothing applies.
    fn effective_directive<'a>(policy: &'a str, name: &str) -> Option<&'a str> {
        let chain: &[&str] = match name {
            "worker-src" => &["worker-src", "child-src", "script-src", "default-src"],
            "script-src" | "style-src" | "img-src" | "media-src" | "connect-src" | "font-src"
            | "frame-src" => &[name, "default-src"],
            _ => &[name],
        };
        chain.iter().find_map(|d| {
            policy
                .split(';')
                .map(str::trim)
                .find(|x| x.starts_with(*d) && x[d.len()..].starts_with(' '))
                .map(|x| x[d.len() + 1..].trim())
        })
    }

    /// Pull one directive's value out of a policy string.
    fn directive<'a>(policy: &'a str, name: &str) -> &'a str {
        policy
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with(name) && d[name.len()..].starts_with(' '))
            .map(|d| d[name.len() + 1..].trim())
            .unwrap_or_else(|| panic!("no {name} in {policy:?}"))
    }
}
