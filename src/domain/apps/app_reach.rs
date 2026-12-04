//! `app_reach` — an app's **declared network reach**, the **code capabilities
//! it requires**, and the per-frame content-security policy derived from what
//! the person granted.
//!
//! The enforcement half of `PROPOSAL-APP-CONVENTION-APPLICATION` §7. The
//! declaration is format (theirs); **the enforcement point is ours and did not
//! exist** — `ANALYSIS-2026-10-19-APPS-ARE-THE-ONE-SLOT-WITH-NO-CONVENTION…` §3
//! named it as the one gap in the app tier that needs no ruling from anybody,
//! and this module is it.
//!
//! ## Two axes, one policy string — and [`Requires`] is NOT a field of [`Reach`]
//!
//! One CSP governs both *where an app may go* (reach, §7, per element kind) and
//! *what it may do with code* (`'unsafe-eval'`, `'wasm-unsafe-eval'`,
//! `worker-src`). They derive into one string here because one `<meta>` carries
//! them, and they are **separate types** because they are separate grants: a
//! reach-derived CSP is a NETWORK policy and cannot be a CODE policy (below).
//! `entity-apps` reached the same shape independently — their `x-eval` is a
//! manifest key **sibling to** `reach`, not inside it — and
//! `ROUTING-2026-11-03-a-entity-apps-…` says so to them in those words. Folding
//! `eval` into `Reach` would retract that in code while the packet said it in
//! prose.
//!
//! ## What the `sandbox` attribute cannot do, and why this is a second mechanism
//!
//! `crate::domain::apps::app_sandbox` is the trust-tier expression and it is *not* the thing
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
//! the payload format is *one self-contained HTML document*. The floor is
//! therefore a **census of the corpus**, re-run whenever the corpus moves.
//!
//! **RE-MEASURED 2026-11-03** (`B-63` step 3, the third run of this census).
//! The invocation, because a census without one is a reading of somebody's
//! disk:
//!
//! ```text
//! cd <entity-apps>; git archive 8a665467 | tar -x -C <tmp>   # master, built fresh
//! cd <tmp>; python3 build.py                                 # → "55 apps"
//! ```
//!
//! ⚠ **55 apps are DECLARED in `dist/index.json` and 52 bundles exist** —
//! `alpine`, `kolibri` and `tinycore` are skipped by their own build
//! (`tools/vm/v86-m1/build/libv86.js` is absent in a plain checkout; it wants
//! `./run.sh vmbuild`). **Every ratio below is over the 52 that were built**,
//! and the three absent ones are the v86 VMs — i.e. exactly the class that
//! carries `WebAssembly`, `new Worker` and a run-time-typed `wss://` relay. So
//! two rows are **floors, not counts**, and are marked `+3?`.
//!
//! | measured (52 built bundles) | bundles | what the policy therefore grants |
//! |---|---|---|
//! | inline `<script>` | **52 / 52**, 1000 blocks | **`script-src 'sha256-…'` per block** — pinned since amendment 1, *not* `'unsafe-inline'` |
//! | `<script src=…>` | 0 / 52 | — (which is why the hash list is not only possible but complete) |
//! | inline event handler (`onclick=`…) | **0 / 52** | no `'unsafe-hashes'` needed |
//! | **a runtime string evaluated as code** | **2 / 52** — `iade` · `runner`, and **both declare `x-eval`** | `'unsafe-eval'`, **per app, on declaration only** ([`Requires`]) |
//! | `WebAssembly.compile`/`instantiate` | 5 / 52 `+3?` — ⚠ **3 of them cannot use it** (below) | `'wasm-unsafe-eval'`, **per release** ([`Requires`]) |
//! | `new Worker` | 9 / 52 `+3?` — ⚠ **7 of them cannot use it** (below) | `worker-src blob:`, **per release** |
//! | `createObjectURL` | 48 / 52 | `data: blob:` in every granting kind |
//! | inline `<style>` | 52 / 52 | `style-src 'unsafe-inline'` |
//! | **a real `@font-face` whose `src` is a `data:` URL** | **1 / 52** — `pdf-tools` | **`font-src data: blob:`** (was `'none'`) |
//! | a nested `<iframe>` in authored markup | 0 / 52 | — |
//! | **a nested frame built at RUN TIME** | **1 / 52** — `iade` (`createElement('iframe')` + `srcdoc`) | `frame-src 'none'` **kept** — measured not to govern an `about:srcdoc` child (below) |
//! | real `<form>` | **0 / 52** | `form-action 'none'` is safe |
//! | a `fetch`/XHR/socket call site | 10 / 52 raw, **6 of them declare `reach`** | — the set this policy is *about* |
//!
//! ⇒ **A reach-derived CSP is a NETWORK policy and cannot be a CODE policy.**
//! `script-src` is not derivable from reach at any granularity. What the policy
//! buys is that an app which did not declare an origin cannot contact one —
//! which is exactly the operator's isolation concern and is worth having on its
//! own. The **code** half is a separate declaration ([`Requires`]), per app,
//! plus the `script-src` **shape** ([`ScriptSources`]).
//!
//! ⚠ This paragraph said *"52 of 52 bundles need `'unsafe-inline'` to run at
//! all"* until 2026-11-03. **They need their own scripts to run**, which is a
//! different requirement and one a host can meet by hash — see the
//! amendment-1 section below. The sentence was true of the mechanism we had
//! reached for and false of the need.
//!
//! ### ⚠ Four rows needed a second look, and that is why they are worded this way
//!
//! **Read every hit before believing a count.** A text scan over inlined
//! single-file bundles over-reports in two specific ways, and both bit this
//! census:
//!
//! 1. **A string or a comment is not a call.** `odins-maze`'s `eval` is a log
//!    string (`'[boot] script eval ('`) — it has cost two sessions now.
//!    `calculator`'s `new Function` is a comment *saying it uses none*.
//!    `photo-editor`'s `fetch` hit is a comment saying the policy refuses it.
//!    `code-editor`/`iade`/`runner`'s `@font-face` hits are CodeMirror's CSS
//!    tokenizer plus a comment stating there is no web font.
//! 2. ⭐ **A shared SDK comment is inlined into every bundle that imports it, so
//!    one comment reads as a corpus-wide pattern.** The raw scan reported
//!    `<iframe` in **7 / 52** bundles. All seven are the *same* `sdk/` comment
//!    about the sandbox constraint. Authored nested frames: **zero**. The one
//!    real nested frame in the corpus (`iade`) has no `<iframe` in its markup at
//!    all — it builds one at run time, so the scan that over-reported by seven
//!    also **under-reported the only true positive**.
//!
//! **And the spelling of a call is not one spelling.** The real `eval` in both
//! declaring apps is `(0, eval)(String(m.code))` — indirect eval, which
//! `\beval\s*\(` does not match. A census regex that finds nothing is a claim
//! about the regex. Both were found by starting from the two manifests that
//! declare `x-eval` and reading the source, then widening the pattern until it
//! agreed.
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
//! builds no bundles — which is why *declared 55* and *present 52* are both
//! stated above. `docs/agents/memory/method-how-we-measure.md`.
//!
//! **`'self'` is inert here and naming it would read as a grant.** A sandboxed
//! `srcdoc` frame has an **opaque** origin, so `'self'` matches nothing; every
//! local source has to be spelled (`data:`, `blob:`). The same trap as
//! `allow="screen-wake-lock"` without the `*` in `dom::games` — the obvious
//! spelling is the one that silently denies.
//!
//! ## ⛔ No code capability is ambient — R5, landed 2026-11-03
//!
//! **This paragraph used to say two grants go to every app** —
//! `'wasm-unsafe-eval'` and `worker-src blob:` — *"and no declaration can say
//! so"*. A declaration can say so now. `PROPOSAL-APP-CONVENTION-APPLICATION`
//! **DRAFT 3 §5.1** seeded `requires` with `eval` · `wasm` · `worker`, the day
//! we asked for it (`A-104`), and **R5 makes the old floor non-conformant**:
//! *"A host **[MUST NOT]** provide … a `requires` capability that the release
//! did not declare."* All three now come from [`Requires`], per release.
//! **APP-19** is the check.
//!
//! ## ⛔⛔ AMENDMENT 1, hours later: our floor **provided `eval`** while
//! ## refusing `'unsafe-eval'` by name — and the capability is the SHAPE
//!
//! We routed `A-109` asking which §5.1 word covers a `blob:` AudioWorklet
//! module. Arch answered that the **defect was in their own §5.1**, not in what
//! we built, and amended DRAFT 3 the same day:
//!
//! > `eval` is **any** script source that runs code the release does not
//! > contain: `'unsafe-eval'`, unpinned `'unsafe-inline'`, or a `blob:` /
//! > `data:` script source. … **The conformant floor admits the release's own
//! > scripts by hash.** Code the release ships is format; code a payload
//! > assembles is `eval`.
//!
//! ⇒ The floor we had shipped (`script-src 'unsafe-inline' blob:`) **was** the
//! `eval` capability: a payload can build a `<script>` from a string, or a
//! blob, and neither needs `'unsafe-eval'`. *"The eval denial is real"* was a
//! measured fact about a token and a false claim about a boundary. **The
//! capability is the shape of `script-src`, not the tokens in it** — gated by
//! [`the_capability_is_the_shape_and_not_the_token`](tests), measured in both
//! engines by the probe's `inline-injected` pair.
//!
//! **The repair, landed the same day as the amendment** —
//! [`ScriptSources`] is the shape axis beside [`Requires`]' capability axis,
//! and [`crate::domain::apps::script_pin`] computes the hashes from the payload we are about
//! to hand the frame:
//!
//! | a release that declared… | `script-src` |
//! |---|---|
//! | nothing | **its own scripts, by hash** — the conformant floor |
//! | `wasm` / `worker` | the same, plus that word's own token |
//! | **`eval`** | unpinned `'unsafe-inline' blob: 'unsafe-eval'` — the shape *is* the grant |
//!
//! **What it costs, measured at `entity-apps` master `3b3b9a7f`** (52 built
//! bundles — the full table is in [`crate::domain::apps::script_pin`]): the markup half costs
//! **nothing** (0 external scripts, 0 inline event handlers, 0 `javascript:`
//! URLs, 1000 inline blocks all pinnable), and `entity-apps` **already
//! hash-pins nine of these bundles itself**, which is where the rule was
//! validated — 225 hashes, set-identical, two implementations.
//!
//! ⏳ **The dated cutover, one per axis — and the two axes have now come
//! apart.** A legacy `app/app-catalog` entry could declare nothing, so
//! [`Requires::granted_for_deployed`] read `wasm` and `worker` as declared for
//! every entry and [`ScriptSources::legacy_catalog_cutover`] pins its payload
//! **plus `blob:`** — because **27 of 52 bundles load the SDK's recorder worklet
//! from a `blob:` URL** and nothing in the corpus needs unpinned inline.
//!
//! ⭐ **The capability axis retired its widening on 2026-11-05** (`B-82`): the
//! publisher now declares [`WASM_KEY`] / [`WORKER_KEY`], so the widening is
//! **scoped to a catalog that cannot speak them** ([`CatalogVocabulary`]) rather
//! than applied to all. ⛔ **The SHAPE axis did not and must not follow it.**
//! `ScriptSources::legacy_catalog_cutover` is about the payload being one inline
//! document whose worklet has no URL but a `blob:` — a property of the *payload
//! kind*, which no `requires` key describes and `AP-16` did not change. Retiring
//! it needs `A-111`'s file set (§5.2), not a declaration. **Two exceptions that
//! read as one are how a cutover half-lands**; they are named apart here on
//! purpose.
//!
//! ⚠⚠ **The conformance note, because arch asked for it in those words**
//! (*"say in your conformance notes that the floor provides `eval` until it
//! lands, rather than claiming R5"*): **the deployed 52-app corpus is served a
//! policy that still provides `eval`**, through that `blob:`, and
//! [`ScriptSources::provides_eval`] is the predicate that says so. A §2.1
//! release is **not** — it gets the pinned floor unless it declares. ⇒ R5 holds
//! on the release path and is waived, dated and visibly, on the legacy one.
//!
//! ⭐ **And the open question amendment 1 does not answer, routed as `A-111`:**
//! `addModule` takes a **URL**, and a sandboxed `srcdoc` document has an opaque
//! origin where `'self'` matches nothing — so there is **no URL for a
//! payload's own bytes other than a `blob:`**, and *"ship it as a file and pass
//! its URL to `addModule`"* has no file to point at in a single-document
//! payload. Either `web-document` gains a multi-resource payload or §5.1 needs
//! a word for *a module built from the release's own bytes* (which is what
//! `worker` already is, one directive over).
//!
//! ⚠⚠ **And the census row is not the blast radius — measured in the shipped UI,
//! 2026-11-03.** 9 bundles call `new Worker` and 5 compile WebAssembly, but
//! **9 of the 52 apps ship their OWN lockdown `<meta>` policy** (`calculator`,
//! `code-editor`, `diagram`, `doc-converter`, `pdf-tools`, `photo-editor`,
//! `slides`, `spreadsheets`, `wordsmith`) with `connect-src 'none'`,
//! `worker-src 'none'` and a `sha256-…` script list. **CSP composes by
//! intersection**, so for those nine *their own policy is the narrower arm* and
//! the capability is unavailable whatever we grant — 7 of the 9 worker callers
//! and 3 of the 5 wasm callers are in that set. ⇒ only `iade` and `llm-chat`
//! can actually use either, and the audio corpus's worklet rides the floor's
//! `blob:`. **"What the host granted" and "what the app can do" are different
//! questions**, which is also why `B-58`'s disclosure cannot be written off a
//! grant alone.
//!
//! ## What is NOT enforced here, and must not be read as enforced
//!
//! - **`links` is not a CSP directive**, and a `<meta>`-delivered policy may
//!   not carry `sandbox`, `frame-ancestors` or `report-uri` at all. Granting
//!   `links` is an `app_sandbox` *and* a page-policy change, never one of them.
//!
//!   ⛔⛔ **This entry used to end *"our tiers grant no popup token, so `links`
//!   is denied today by structure"* — and that was a true sentence about half a
//!   capability, printed as a claim about the whole one.** `links` is two
//!   mechanisms wearing one word:
//!
//!   | the vector | the mechanism that governs it | was it denied? |
//!   |---|---|---|
//!   | open an outside page in a **new** browsing context | `sandbox`'s `allow-popups`, which no tier grants | ✅ yes, by structure — the sentence was right |
//!   | navigate **this frame** to an outside page | the **embedder's** `frame-src`, which the browser delivery did not have | ⛔ **no, and it was wide open** |
//!
//!   The author of that sentence checked popups, found them structurally shut,
//!   and wrote down that the capability was shut. Nothing was careless: the
//!   mechanism named was real, the denial named was real, and the paragraph sat
//!   in a section headed *"what is NOT enforced here"* — the one place a reader
//!   goes to find holes. **It is amendment 1's lesson one capability over**
//!   (there, `eval` was reported off the absence of `'unsafe-eval'` while an
//!   assembled script ran anyway): *a refusal established for one mechanism is
//!   not a refusal of the capability — enumerate the vectors, then deny each
//!   one.* ⇒ `AP76`.
//!
//!   Both halves are now denied, and by two different modules: popups by
//!   `app_sandbox`'s token census, self-navigation by the page policy below.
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
//! - ⛔⛔ **SINCE 2026-11-04 THE BROWSER DELIVERY EMITS A PAGE POLICY TOO, and
//!   it exists to close a channel nothing in this module could see: an app
//!   frame NAVIGATING ITSELF.**
//!
//!   Every directive derived here governs what the app *loads*. None of them
//!   governs where it *goes* — and a frame's own policy cannot, because the
//!   policy that governs a nested context's navigation is the **embedder's**.
//!   `sandbox` does not cover it either: it blocks *top-level* navigation, and
//!   this is the frame navigating itself. So
//!   `location = "https://outside/?" + data` was an outbound channel for every
//!   embedded app, **with `Reach::DENY` in force and no violation anywhere.**
//!   Arch found it by review (`ROUTING-2026-11-04-b-entity-system-architecture-…`
//!   §2, DRAFT 4 — `links` is the word for granting it); we measured it.
//!
//!   **Measured 2026-11-04, Firefox 149 and Chrome, identical verdicts, the
//!   control holding** (`csp-probe` arms `N1`–`N3`):
//!
//!   | arm | page policy | result |
//!   |---|---|---|
//!   | `N1` **control** | none — the browser delivery as it shipped | ⛔ **the bytes got out**: `/exfil?secret=…` arrived at an origin the app was never granted, while its `fetch` to that same origin was blocked |
//!   | `N2` the fix | `frame-src 'self' blob:`, read from `index.html` | **blocked**, and the engine names `frame-src` |
//!   | `N3` the desktop | the shell's own string, read from `tauri.conf.json` | **already closed** |
//!
//!   ⭐⭐ **`N3` is the finding, not `N1`.** The shell has carried
//!   `frame-src 'self' blob:` since it shipped — for frame *loading*, by a
//!   deployer-hardening instinct, with no connection to this channel — so the
//!   hole was open in the browser and closed on the desktop **the whole time**,
//!   and the two deliveries' policies had never been compared on this
//!   directive. The six-capability defect above is the same asymmetry read the
//!   other way round, which is why it is filed here: *the intersection of our
//!   two deliveries is a surface, and nobody owned it.*
//!   [`both_deliveries_agree_on_the_frame_navigation_boundary`](tests) is the
//!   enforcement point.
//!
//!   ⚠ **The browser page policy carries `frame-src` and NOTHING ELSE, and that
//!   is a MUST rather than a minimalism** — the intersection cuts both ways, so
//!   a `default-src`/`connect-src`/`script-src` added to `index.html` would
//!   revoke every app's granted reach and take `WebAssembly.compile` with it,
//!   exactly as the shell did for six capabilities. Arms `S11`/`S12` are the
//!   evidence that this one directive costs the corpus nothing: the pinned
//!   floor and a granted origin, re-measured under it, probe for probe, with
//!   **zero narrowing moves in either engine**.
//!   [`the_browser_page_policy_carries_only_the_navigation_boundary`](tests)
//!   is what makes adding a second directive fail `make test` rather than
//!   silently cost the corpus a capability.
//! - **Whether the policy is honoured is not this module's claim — it is the
//!   probe's**, and the probe has run. `tools/e2e/csp-probe/` measures it in
//!   Firefox 149 and Chrome, per element kind, against a control arm that proves
//!   an *unpoliced* frame reaches the same origin. Re-run it when this
//!   derivation changes: `make e2e-grid GRID_PORT=4455 && make csp-probe
//!   WEBDRIVER=http://localhost:4455`.
//!
//!   **Measured 2026-11-03 for this change, both engines, 24/24 checks and the
//!   control holding** (Firefox 149 and Chrome, `GRID_PORT=4455`/`4466`):
//!
//!   | asked | answer |
//!   |---|---|
//!   | is the floor's eval denial real? | **yes** — `(0, eval)('1+1')` throws, and the engine names `script-src blocked eval` |
//!   | is the `x-eval` grant real? | **yes** — the same call returns `2` under `Requires { eval: true, ..Requires::NONE }`, with the network arms unchanged |
//!   | does `font-src data: blob:` admit a run-time `data:` `@font-face`? | **yes** — no `font-src` violation. ⚠ **Falsified**: pinning the policy back to `font-src 'none'` reproduces `violation: font-src blocked data`, so the arm sees a refusal when there is one |
//!   | does `frame-src 'none'` break IADE's nested `srcdoc` frame? | **no** — the child runs and no violation fires, **while the control arm (same directive, a frame from a URL) is refused and reported**. The directive governs a URL child, not an `about:srcdoc` one |
//!
//!   ⚠ **Two of those four needed a control arm of their own**, because a
//!   failed load and a refused load are indistinguishable from the outside: a
//!   font whose bytes do not parse fails exactly like one CSP blocked, and a
//!   frame the policy refuses is handed `about:blank` and **fires `onload`
//!   anyway**. The first cut of the frame arm read that `onload` as success.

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

/// The **code capabilities** a release declared it requires — the other axis of
/// the policy, and deliberately not part of [`Reach`] (see the module doc).
///
/// **`PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §5.1 is the vocabulary**, and
/// it is the three entries we asked for, answered the day we asked
/// (`A-104` → `ROUTING-2026-11-03-b-entity-system-architecture-…`, answered in
/// arch's `ROUTING-2026-11-03-b-entity-browser-rust-entity-apps-…` §1):
///
/// | entry | the release means | `web-document` binding (§5.1's own table) |
/// |---|---|---|
/// | `eval` | turns run-time strings into code | `'unsafe-eval'` |
/// | `wasm` | compiles WebAssembly | `'wasm-unsafe-eval'` |
/// | `worker` | starts a worker from its own bytes | a worker policy admitting `blob:` |
///
/// ⛔ **R5 is why these are fields and not a floor.** *"A host **[MUST NOT]**
/// provide … a `requires` capability that the release did not declare."* Until
/// 2026-11-03 we granted `wasm` and `worker` to every app because nothing could
/// declare them — which §12 names as one of the two findings that earned the
/// vocabulary. **APP-19** is its check: two releases, one requiring `wasm` and
/// one not, each compiling WebAssembly; the first runs it and the second is
/// refused.
///
/// ⚠ **The words are kind-neutral; the tokens are `web-document`'s.** A
/// `compute-program` runner reads the same three words and means something else
/// by them, which is why the entry names a capability and not a CSP token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Requires {
    /// The app turns a **runtime string** into code (`eval`, `new Function`).
    /// Granted as `script-src 'unsafe-eval'`, per app, on declaration only.
    ///
    /// ⚠ **This is a real grant and the host says so out loud** — §5.1 says it
    /// too, in its own words (*"a real widening, not a formality"*), and
    /// **[SHOULD]** be told to the person before running.
    ///
    /// ⛔ **It buys the unpinned SHAPE, not one token** (amendment 1): a
    /// declaring release's scripts stop being pinned, so it may assemble code
    /// as well as `eval` a string. This doc said *"the floor already grants
    /// `'unsafe-inline'` … this adds exactly one capability"* until
    /// 2026-11-03 — both halves of which are now the other way round.
    /// Both apps that declare it also declare `connect: "any"`, and
    /// `'unsafe-eval'` + `any` is precisely *fetch a string from anywhere and
    /// run it*. For `iade` and `runner` that string is the person's own typed
    /// line, which is the whole point of the app. The disclosure surface that
    /// has to say so is `B-58`.
    pub eval: bool,
    /// The app compiles WebAssembly (`'wasm-unsafe-eval'`).
    ///
    /// ⭐ **5 of 55, and NOT the five this doc used to name** — corrected
    /// 2026-11-05 on the publisher's own derivation (`AP-16`, `B-82`). Our count
    /// came from grepping built bundles and was wrong in both directions:
    /// `wordsmith`/`doc-converter`'s hit is the *string*
    /// `"[object WebAssembly.Module]"` inside a type check, PDF Editor's five
    /// sites are all gated (no `wasmUrl` is ever set), and the three v86 VMs —
    /// which a plain checkout cannot build, so our instrument could not see them
    /// — replace them. The declarers are `alpine` · `kolibri` · `tinycore` ·
    /// `llm-chat` · `iade`.
    pub wasm: bool,
    /// The app starts a worker. **6 of 55** — `alpine` · `kolibri` ·
    /// `tinycore` · `llm-chat` · `iade` · `iptv`.
    ///
    /// ⭐ **6, not the 9 this doc used to claim**: ours counted seven lockdown
    /// apps whose worker paths never run, **and missed `iptv` entirely**
    /// (hls.js with `enableWorker: true` in all three `Hls` configs). Theirs is
    /// *derived* from every script each entry runs, vendored libraries included,
    /// and falsified three ways — `AP77` done right, by the counterpart.
    ///
    /// ⛔⛔ **DRAFT 4 narrowed what this word MEANS, and every one of our six is
    /// on the wrong side of the line.** DRAFT 3 bound `worker` to
    /// `worker-src blob:`; **DRAFT 4 §5.1 binds it to a worker started from a
    /// SHIPPED FILE, and makes a `blob:` worker, script or worklet `eval`**
    /// (arch's `ROUTING-2026-11-04-b-…`, which answered this as `A-111` and
    /// ruled the asymmetry the opposite way from our guess). All six of these
    /// start their workers from a `blob:`, because a one-document payload has no
    /// other URL (`A-111`) ⇒ **arch's own words: *"the six `x-worker` apps are
    /// `eval` until their workers ship as files."***
    ///
    /// ⚠ **So this field is a true record of what the publisher declared and a
    /// LAGGING name for what they need**, and the gap is two other seats' work,
    /// not a thing to paper over here: the publisher declares `eval` per app or
    /// ships its workers as files (theirs), and
    /// [`WORKER_SRC_GRANTED`] learns to name a shipped worker's URL instead of
    /// `blob:` only (ours, `A-114`). ⛔ **Do not "fix" the second before the
    /// first**: our `worker` grants `blob:` today, which is exactly what these
    /// six need to run, so narrowing it alone takes all six dark with no
    /// declaration anywhere that could turn them back on — `B-55` again, by
    /// vocabulary.
    pub worker: bool,
}

/// ⭐ **Whether a deployed catalog can say `wasm` and `worker` at all** — the
/// one bit [`Requires::granted_for_deployed`] needs, and the reason the dated
/// widening could be scoped instead of deleted (`B-82`).
///
/// ⛔⛔ **DERIVED from the catalog's own entries, never listed and never dated
/// by hand** — `AP77`: *a check keyed on an identifier goes blind when the
/// identifier moves and prints like a clean run.* A date comparison would need
/// a publish timestamp the catalog does not carry; a publisher allowlist would
/// go stale the first time somebody else ships an app corpus. **What the
/// catalog demonstrates about itself is the only input that cannot drift.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogVocabulary {
    /// At least one entry declared `wasm` or `worker`, so **absence is a
    /// publisher saying no** and every entry is taken at its word.
    DeclaresCodeCapabilities,
    /// ⏳ No entry declared either, so this catalog either predates `AP-16`
    /// (2026-11-04) or comes from a producer that cannot spell the keys. The
    /// dated widening applies, because silence here is *"could not say"* and
    /// not *"said no"*.
    PreCodeCapabilities,
}

impl CatalogVocabulary {
    /// Derive it from a catalog's entries.
    ///
    /// ⚠ **`eval` deliberately does NOT count.** `x-eval` is `entity-apps`'
    /// own extension and predates `AP-16` by months — `runner` and `iade` have
    /// carried it since before the other two keys existed, so a catalog that
    /// declares only `eval` proves nothing about whether it *could* have
    /// declared the other two. Counting it would read the oldest catalogs we
    /// hold as the newest, which is the failure this function exists to avoid.
    pub fn of<'a>(entries: impl IntoIterator<Item = &'a Requires>) -> Self {
        if entries.into_iter().any(|r| r.wasm || r.worker) {
            Self::DeclaresCodeCapabilities
        } else {
            Self::PreCodeCapabilities
        }
    }
}

/// A `requires` entry this host does not understand — **R4 fails closed**:
/// *"A host **[MUST NOT]** run a release with a `requires` entry it does not
/// understand or will not meet."* Held, shown and served, never run (APP-12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownRequirement(pub String);

impl std::fmt::Display for UnknownRequirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "requires an unknown capability {:?}", self.0)
    }
}

impl Requires {
    /// The posture a release that declared nothing runs at: no code capability
    /// beyond what the payload format itself forces. **The default, and R5's
    /// floor.**
    pub const NONE: Self = Self { eval: false, wasm: false, worker: false };

    /// ⭐ **What this host GRANTS a deployed entry** — the declared set, widened
    /// by the dated cutover **only when the catalog it came from cannot speak
    /// the words at all** (`AP81`: a disclosure surface shows what the host
    /// granted, never what the publisher declared).
    ///
    /// ## Why this is not an unconditional widening any more
    ///
    /// Until 2026-11-05 this function was `legacy_catalog_cutover`, and it read
    /// **every** deployed entry as if it had declared `wasm` and `worker` —
    /// because the deployed catalog shape genuinely could not say them, and
    /// withholding them would have taken the three VMs, `llm-chat`, `iade` and
    /// `iptv` dark with no declaration anywhere that could turn them back on.
    ///
    /// **`entity-apps` closed that on 2026-11-04** (`AP-16`): six apps now carry
    /// `x-wasm` / [`WORKER_KEY`] in their manifests, and `build.py` passes the
    /// whole `x-` family into `dist/index.json`, so **the catalog can now say
    /// them** and [`crate::domain::apps::ingest`] reads them. ⇒ the widening retires for
    /// any catalog that speaks the vocabulary, which is 49 of 55 apps no longer
    /// being granted two capabilities they never asked for.
    ///
    /// ## ⛔⛔ Why it cannot simply be DELETED, which is what `B-82` said to do
    ///
    /// **A catalog already in a returning profile's tree was published before
    /// 2026-11-04 and carries none of the new keys.** Narrowing unconditionally
    /// would read that silence as *"declares nothing"* and take the six dark on
    /// exactly the profiles that cannot re-fetch — which is `B-55` a third time,
    /// now by vocabulary rather than by format.
    ///
    /// ⇒ the widening becomes **scoped to the catalog, derived from its own
    /// population** ([`CatalogVocabulary::of`]), never listed and never dated by
    /// hand — `AP77`. A pre-`AP-16` catalog keeps its six apps alive; a
    /// post-`AP-16` catalog is taken at its word, in both directions.
    ///
    /// ⏳ **This is still an exception to R5 and it still has an end**: the day
    /// no reachable profile holds a pre-`AP-16` catalog, [`CatalogVocabulary`]
    /// loses its second variant and this function becomes the identity. The gate
    /// that fails if the floor starts granting them ambiently is
    /// `a_release_that_declared_nothing_gets_no_code_capability`; the gate that
    /// fails if this widening stops being conditional is
    /// `a_catalog_that_declares_the_words_is_taken_at_its_word`.
    pub fn granted_for_deployed(self, vocabulary: CatalogVocabulary) -> Self {
        match vocabulary {
            // Taken at its word, in both directions — an absent `x-wasm` is now
            // the publisher saying *no*, the way an absent `x-eval` always was.
            CatalogVocabulary::DeclaresCodeCapabilities => self,
            CatalogVocabulary::PreCodeCapabilities => {
                Self { eval: self.eval, wasm: true, worker: true }
            }
        }
    }

    /// Read §2.1's `requires: [* requirement]`, **failing closed on an entry we
    /// do not understand** (R4, APP-12). `Ok` means every word was one of
    /// §5.1's three; `Err` names the first that was not, and the caller's only
    /// conformant move is to not run the release.
    pub fn from_entries<S: AsRef<str>>(entries: &[S]) -> Result<Self, UnknownRequirement> {
        let mut out = Self::NONE;
        for e in entries {
            match e.as_ref() {
                "eval" => out.eval = true,
                "wasm" => out.wasm = true,
                "worker" => out.worker = true,
                other => return Err(UnknownRequirement(other.to_string())),
            }
        }
        Ok(out)
    }

    /// The §2.1 spelling, in the fixed order the vocabulary lists, for a
    /// release we mint.
    pub fn to_entries(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for (on, word) in [(self.eval, "eval"), (self.wasm, "wasm"), (self.worker, "worker")] {
            if on {
                out.push(word);
            }
        }
        out
    }

    /// Does this app ask for any code capability at all? The predicate a
    /// disclosure surface needs before it decides whether to say anything —
    /// [`Reach::is_offline`]'s counterpart on this axis.
    pub fn is_plain(&self) -> bool {
        !self.eval && !self.wasm && !self.worker
    }
}

/// The catalog/manifest key carrying the eval declaration — `entity-apps`'
/// local extension, a **top-level key sibling to `reach`** (their build passes
/// the whole `x-` family through, so it costs them nothing).
///
/// ⏳ **Retire this when §2.1 `requires` has a vocabulary**: then an app writes
/// `requires: ["eval"]`, we read that, and the rename happens once, with them,
/// the way §8 renames the other `x-` families. Until then this is the only
/// spelling a deployed producer can carry.
pub const EVAL_KEY: &str = "x-eval";

/// The catalog/manifest key carrying the **WebAssembly** declaration — the same
/// `x-` family, shipped by `entity-apps` on 2026-11-04 (`AP-16` → `B-82`).
///
/// ⭐ **Read from `dist/index.json`, which is the only place it survives.** The
/// same declaration is in `dist/source/{apps,games}/{id}/manifest.json`, and
/// reading it *there* was what `B-82` was filed to do — but
/// [`crate::domain::apps::ingest::IngestedApps::declarations`] is **empty on the
/// tree-read path by construction**, and the tree-read path is precisely the one
/// that grants a returning profile's CSP. A declaration read only at
/// `--ingest-apps` time would be correct in the minter and silently absent in
/// the player. `build.py` passes the whole `x-` family into the catalog, so this
/// spelling is carried by both and round-trips through `app/app-catalog`.
pub const WASM_KEY: &str = "x-wasm";

/// The catalog/manifest key carrying the **worker** declaration. See
/// [`WASM_KEY`] for why it is read from the catalog and not the source manifest,
/// and [`Requires::worker`] for why DRAFT 4 means something narrower by the word
/// than any of its six declarers actually does.
pub const WORKER_KEY: &str = "x-worker";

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
    // ⛔⛔ **COMPUTED, never this literal.** `csp_for` always replaces this
    // value, from [`ScriptSources`]: the payload's own scripts by hash (the
    // conformant floor, amendment 1), or the unpinned shape an `eval`
    // declaration buys. The literal kept here is the **denial**, so a loop that
    // ever forgot to substitute emits a policy that runs nothing rather than
    // one that runs everything — and the directive keeps its position, which is
    // part of the gate-able string.
    //
    // ⚠ It said `'unsafe-inline' blob:` until 2026-11-03, and that was a floor
    // which **provided `eval` to every app while refusing `'unsafe-eval'` by
    // name**. See the module doc's amendment-1 section: the capability is the
    // thing R5 governs, not the token.
    ("script-src", "'none'"),
    ("style-src", "'unsafe-inline'"),
    // Present and DENYING: a release that does not require `worker` gets no
    // worker source at all. `csp_for` replaces this value when it does.
    ("worker-src", "'none'"),
    // A font built out of the bundle's own bytes — `pdf-tools` constructs
    // `@font-face { src: url(data:font/opentype;base64,…) }` at run time for a
    // PDF's embedded fonts (1/52, measured). `LOCAL`, not a new spelling: §7 is
    // normative that *"local schemes such as `data:` and `blob:` are not
    // reach"*, and `font-src 'none'` denied for one element kind exactly what
    // the three granting kinds below hand out. That inconsistency was ours;
    // `entity-apps` found it (their own host floor says `font-src data:`) and
    // `AE-2` is this line. **A `data:` font has no URL to fetch.**
    ("font-src", LOCAL),
    // ⚠ NOT a measured zero any more, and kept denying on EVIDENCE rather than
    // on the old zero: `iade` builds a sandboxed `srcdoc` frame at run time
    // (1/52, and no `<iframe` appears in its markup). The probe asked both
    // engines — `frame-src 'none'` refuses a frame loaded from a **URL** and
    // does **not** govern an `about:srcdoc` child, so IADE's preview frames
    // run and this denial costs the corpus nothing. Two arms, because "no
    // violation arrived" alone cannot tell that from a rig that sees nothing.
    ("frame-src", "'none'"),
    ("object-src", "'none'"),
    ("form-action", "'none'"),
    ("base-uri", "'none'"),
];

/// The three kinds that carry granted origins, in policy order.
const KINDS: &[&str] = &["connect-src", "img-src", "media-src"];

/// Local sources granted to every kind that grants anything: a bundle's own
/// generated bytes. `48/52` bundles call `createObjectURL`, and **`'self'` is
/// not available** — an opaque origin matches nothing.
///
/// Used by the three granting kinds *and* by `font-src` (a `data:` font is the
/// same class of local bytes — §7: *"local schemes … are not reach"*), so the
/// rule has one spelling and a kind cannot drift from it silently.
const LOCAL: &str = "data: blob:";

/// The three tokens §5.1's three words bind to **for `web-document`**. Spelled
/// once each, so the grep that asks *"where could this ever be granted"* has
/// one answer per capability.
const EVAL_TOKEN: &str = "'unsafe-eval'";
const WASM_TOKEN: &str = "'wasm-unsafe-eval'";
/// Not a token but a whole directive value: `worker-src` denies in [`FLOOR`]
/// and is replaced, rather than widened, when the release requires a worker.
///
/// ⛔⛔ **`blob:` ONLY — so this directive cannot name a worker a release
/// SHIPS AS A FILE, and that is a limit of ours, measured, with a separate
/// platform limit sitting behind it.** DRAFT 4 §5.1 splits the word in two: a
/// worker started from a shipped file is `worker`; a `blob:` worker is `eval`.
/// This constant can only express the second one, so the `worker` capability as
/// DRAFT 4 defines it is **not expressible here at all** — and widening it is
/// not enough:
///
/// **Measured 2026-11-04, Firefox 149 and Chrome, identical verdicts**
/// (`csp-probe` arms `W1`–`W4`, `APP-25`/`APP-28` — the fact DRAFT 4 §1 says is
/// measured nowhere): a dedicated worker needs the starting document's
/// **effective** origin to be real. `W3` and `W4` are the same URL, same worker
/// file, same `worker-src`, and differ only in `sandbox`'s
/// `allow-same-origin` — allowed and blocked respectively. ⇒ a shipped worker
/// requires a **per-release origin** plus `allow-same-origin`; it is
/// unreachable from the `srcdoc` tier every third-party app takes, whatever
/// this directive says.
///
/// ⚠ So there are **two** blockers between us and `worker`, and fixing this
/// constant alone would produce a policy that grants what the platform still
/// refuses. The deployment half is the expensive one (`B-73`), and it may land
/// on the desktop before the browser.
const WORKER_SRC_GRANTED: &str = "blob:";

/// The **unpinned** `script-src` sources — what an `eval` declaration buys.
///
/// ⛔ **This shape IS the `eval` capability**, by amendment 1's definition and
/// not by its own tokens: unpinned `'unsafe-inline'` lets a payload build a
/// script element from a string, and `blob:` lets it build a module. Neither
/// needs `'unsafe-eval'`. It is spelled once, here, so the grep for *"where
/// could a release ever be handed eval"* has one answer.
const SCRIPT_UNPINNED: &str = "'unsafe-inline' blob:";

/// How `script-src` is spelled for one payload — the **shape** axis, alongside
/// [`Requires`]' capability axis.
///
/// `PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3 amendment 1**: *"The
/// conformant floor admits the release's own scripts by hash. Code the release
/// ships is format; code a payload assembles is `eval`."* The host holds the
/// verified payload, so it can compute the hashes — [`crate::domain::apps::script_pin`] is
/// the rule and its validation.
///
/// ⚠ **The two shapes are mutually exclusive, and that is a fact about CSP, not
/// a choice:** a `script-src` containing a hash makes `'unsafe-inline'` inert
/// in every engine. So a payload that needs an unpinned inline script needs the
/// unpinned shape *instead of* pinning, never beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptSources<'a> {
    /// Only the scripts the payload ships, by hash. **The conformant floor:** a
    /// release that declared nothing gets no way to run code it does not
    /// contain.
    ///
    /// `own_modules` additionally admits `blob:`, which is a module the payload
    /// builds from its own bytes — the SDK recorder worklet, 27 of 52 bundles.
    /// ⏳ **That is still `eval` under amendment 1** and is reachable only from
    /// [`ScriptSources::legacy_catalog_cutover`], dated, with one call site.
    Pinned { hashes: &'a [String], own_modules: bool },
    /// Unpinned ([`SCRIPT_UNPINNED`]) — what an `eval` declaration buys, and
    /// the shape every app ran under until 2026-11-03.
    Unpinned,
}

impl<'a> ScriptSources<'a> {
    /// The shape a **release's own declaration** selects (R5). Two values, and
    /// the third is not reachable from a declaration.
    pub fn for_release(requires: &Requires, hashes: &'a [String]) -> Self {
        if requires.eval {
            Self::Unpinned
        } else {
            Self::Pinned { hashes, own_modules: false }
        }
    }

    /// ⏳ **The shape for a legacy `app/app-catalog` entry** — pinned, plus
    /// `blob:`. A dated host posture with one call site, like
    /// [`Requires::legacy_catalog_cutover`] beside it.
    ///
    /// **Why `blob:` and not the unpinned shape, measured at `entity-apps`
    /// master `3b3b9a7f`** (52 built bundles):
    ///
    /// - **27 bundles load an AudioWorklet module from a `blob:`** — the SDK's
    ///   recorder (`sdk/audio.js`: `createObjectURL(new Blob([REC_SRC], …))` →
    ///   `audioWorklet.addModule`). `addModule` takes a **URL**, and a
    ///   sandboxed `srcdoc` document has an opaque origin where `'self'` matches
    ///   nothing — so **there is no URL for a payload's own bytes other than a
    ///   `blob:`**, and amendment 1's *"ship it as a file and pass its URL"* has
    ///   no file to point at in a single-document payload. Routed as `A-111`.
    /// - **Nothing in the corpus needs unpinned inline.** The only two bundles
    ///   that build a script element (`doc-converter`, `wordsmith`) do it in
    ///   `setImmediate`'s feature-detection fallback, behind a `MessageChannel`
    ///   branch every modern engine takes — and **both already ship their own
    ///   hash-only policy**, so a pinned shape refuses nothing they can use
    ///   today.
    ///
    /// ⇒ pinning the legacy corpus costs nothing measurable and takes away the
    /// class amendment 1 is about (a string from a document turning into code).
    /// ⛔ **Delete with `Requires::legacy_catalog_cutover`** when the catalog
    /// carries `requires` (`B-62` increment 4): then an app that records
    /// declares it, and the ones that do not stop being handed it.
    pub fn legacy_catalog_cutover(hashes: &'a [String]) -> Self {
        Self::Pinned { hashes, own_modules: true }
    }

    /// Does this shape hand the payload a way to run code it does not contain —
    /// amendment 1's `eval`, whatever the tokens say? The predicate a
    /// conformance note has to be written against.
    #[cfg_attr(not(test), allow(dead_code))] // the conformance predicate; only its tests read it today
    pub fn provides_eval(&self) -> bool {
        match self {
            Self::Unpinned => true,
            Self::Pinned { own_modules, .. } => *own_modules,
        }
    }
}

/// Which shape a **caller** selects, because only the call site knows what it
/// is reading: a §2.1 `release` (whose declaration decides) or a legacy
/// `app/app-catalog` entry (which cannot declare).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptPosture {
    /// A release: `requires` decides (R5).
    Declared,
    /// ⏳ A legacy `app/app-catalog` entry. Dated — see
    /// [`ScriptSources::legacy_catalog_cutover`].
    ///
    /// ⚠⚠ **The name is now narrower than the meaning, and there is a SECOND
    /// caller** (`B-62` increment 6b): what this variant selects is *pinned,
    /// plus a module built from the payload's own bytes*, and a **release**
    /// minted from the deployed corpus needs exactly that for the SDK recorder
    /// worklet — 30 of 57 built documents, none of which ships its own policy.
    /// That is `A-111`, open with arch, and `crate::domain::apps::view::script_posture_for`
    /// is the one place the waiver is decided. ⛔ **Renaming this variant waits
    /// for `A-111`'s answer**, because the answer decides whether the concept
    /// survives at all: if §5.1 gains a word for it, this becomes
    /// [`Self::Declared`] with a requirement behind it and the variant is
    /// deleted rather than renamed.
    LegacyCatalog,
}

/// Derive the per-frame policy from what the person **granted** (§7:
/// *"built from what was granted"*, never from what was declared) — the network
/// axis in `granted`, the code axis in `requires`, and the `script-src` **shape**
/// in `scripts` (amendment 1: the payload's own scripts are format, anything
/// else is `eval`).
///
/// Deterministic order and single spaces, so the string is a gate-able value.
pub fn csp_for(granted: &Reach, requires: &Requires, scripts: &ScriptSources) -> String {
    let mut out = String::new();
    for (name, value) in FLOOR {
        // **The code axis, and the only place it is spelled.** Each of these is
        // a capability the release had to declare (§5.1) — appended to, or
        // substituted for, a floor that denies it. The floor stays the thing
        // every release gets; these stay the things one asked for (R5).
        match (*name, requires) {
            // `script-src` is the one directive whose floor value is COMPUTED.
            // Built as a list so a `'none'` is emitted only when the list would
            // otherwise be empty: `'none'` beside another source is not a
            // narrowing, it is a token engines disagree about.
            ("script-src", r) => {
                let mut sources: Vec<String> = Vec::new();
                match scripts {
                    ScriptSources::Pinned { hashes, own_modules } => {
                        sources.extend(hashes.iter().cloned());
                        if *own_modules {
                            sources.push("blob:".to_string());
                        }
                    }
                    ScriptSources::Unpinned => sources.push(SCRIPT_UNPINNED.to_string()),
                }
                if r.wasm {
                    sources.push(WASM_TOKEN.to_string());
                }
                if r.eval {
                    sources.push(EVAL_TOKEN.to_string());
                }
                if sources.is_empty() {
                    sources.push("'none'".to_string());
                }
                let _ = write!(out, "{name} {}", sources.join(" "));
            }
            // Replaced, not widened: `'none' blob:` is not a narrowing of
            // `'none'`, it is a policy with a dead token in it.
            ("worker-src", r) if r.worker => {
                let _ = write!(out, "{name} {WORKER_SRC_GRANTED}");
            }
            _ => {
                let _ = write!(out, "{name} {value}");
            }
        }
        out.push_str("; ");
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
    delivery: &crate::domain::apps::app_sandbox::AppDelivery,
    bundle_html: &str,
    granted: &Reach,
    requires: &Requires,
    posture: ScriptPosture,
) -> String {
    match delivery {
        crate::domain::apps::app_sandbox::AppDelivery::Srcdoc => {
            // ⭐ The hashes come from the bytes we are about to hand the frame,
            // computed here and nowhere else: a policy pinned to a *different*
            // document than the one it travels with refuses everything, and the
            // only way to be sure they are the same document is to take them
            // from the same value.
            let hashes = match (posture, requires.eval) {
                // Unpinned either way — the declaration already bought it, so
                // there is nothing to pin and nothing to compute.
                (_, true) => Vec::new(),
                (ScriptPosture::Declared | ScriptPosture::LegacyCatalog, false) => {
                    crate::domain::apps::script_pin::script_source_list(bundle_html)
                }
            };
            let scripts = match (posture, requires.eval) {
                (_, true) => ScriptSources::Unpinned,
                (ScriptPosture::Declared, false) => {
                    ScriptSources::for_release(requires, &hashes)
                }
                (ScriptPosture::LegacyCatalog, false) => {
                    ScriptSources::legacy_catalog_cutover(&hashes)
                }
            };
            with_policy(bundle_html, &csp_for(granted, requires, &scripts))
        }
        // Not "policy omitted" — there is no carrier at this tier. Returning
        // the bytes unchanged is the honest result, and the caller does not use
        // it (a `Src` frame takes a URL), so this is the statement a gate reads.
        crate::domain::apps::app_sandbox::AppDelivery::Src(_) => bundle_html.to_string(),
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
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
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

    /// The pinned shape for a payload carrying **no** scripts: the shortest
    /// spelling of the floor, and the one the probe's pinned file holds. Every
    /// scenario below that is about the network axis uses it, so a policy's
    /// `script-src` cannot quietly become the subject of a reach assertion.
    const NO_SCRIPTS: ScriptSources<'static> =
        ScriptSources::Pinned { hashes: &[], own_modules: false };

    /// A one-script payload, and the source its policy must carry.
    fn one_script() -> (&'static str, Vec<String>) {
        let html = "<!doctype html>\n<html><head><meta charset=\"utf-8\">\
                    <script>go()</script></head><body></body></html>";
        (html, crate::domain::apps::script_pin::script_source_list(html))
    }

    /// **The defect this module exists for.** An app that declared nothing must
    /// not be able to contact anything, in any of the three kinds. This is the
    /// assertion that would have to be deliberately deleted.
    #[test]
    fn an_app_that_declared_nothing_reaches_no_network_in_any_kind() {
        let p = csp_for(&Reach::DENY, &Requires::NONE, &NO_SCRIPTS);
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
        let p = csp_for(&r, &Requires::NONE, &NO_SCRIPTS);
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
        let p = csp_for(&r, &Requires::NONE, &NO_SCRIPTS);
        assert!(directive(&p, "media-src").split(' ').any(|t| t == "*"), "{p}");
        assert!(!directive(&p, "connect-src").split(' ').any(|t| t == "*"), "{p}");
        assert!(!directive(&p, "img-src").split(' ').any(|t| t == "*"), "{p}");
    }

    /// The floor is what lets the payload **format** run at all — and nothing
    /// more. The inverse assertions are the ones that matter: **none of §5.1's
    /// three capabilities is in it**, because R5 forbids providing one a
    /// release did not declare, and `'unsafe-eval'` in particular is the token
    /// that would make the whole policy decorative.
    ///
    /// ⛔ **Rewritten 2026-11-03 (amendment 1).** It used to assert
    /// `'unsafe-inline'` and `blob:` were IN the floor, on the ground that the
    /// format needs them — and that floor **provided `eval` to every app**
    /// (unpinned inline builds a script element from a string; `blob:` builds a
    /// module). The format's real need is *the payload's own scripts*, which a
    /// host can pin because it holds the payload.
    #[test]
    fn the_floor_grants_what_the_single_file_format_needs_and_nothing_more() {
        let (html, sources) = one_script();
        let p = csp_for(&Reach::DENY, &Requires::NONE, &ScriptSources::Pinned {
            hashes: &sources,
            own_modules: false,
        });
        let script = directive(&p, "script-src");
        // The payload's own script, by hash — the format, and the whole of it.
        assert_eq!(sources.len(), 1, "{html}");
        assert_eq!(script, sources[0], "the pinned floor is exactly the payload's scripts: {p}");
        assert!(
            !script.contains("'unsafe-inline'"),
            "unpinned inline IS the eval capability (amendment 1), and no release declared it: {script}"
        );
        assert!(
            !script.split(' ').any(|t| t == "blob:"),
            "a blob: script source IS the eval capability (amendment 1): {script}"
        );
        for token in [EVAL_TOKEN, WASM_TOKEN] {
            assert!(
                !script.split(' ').any(|t| t == token),
                "the FLOOR must not carry {token} — R5: a host MUST NOT provide a capability the \
                 release did not declare. A release that needs it says so (§5.1): {script}"
            );
        }
        assert_eq!(
            directive(&p, "worker-src"),
            "'none'",
            "the FLOOR must not grant a worker source: 43 of 52 bundles start no worker, and the \
             9 that do declare `worker` (§5.1). R5."
        );
        // `font-src` GRANTS the local schemes now (AE-2, `pdf-tools`), and it
        // grants exactly what the three network kinds grant — one spelling of
        // "a bundle's own bytes are not reach".
        assert_eq!(directive(&p, "font-src"), LOCAL);
        assert_eq!(directive(&p, "frame-src"), "'none'");
        assert_eq!(directive(&p, "form-action"), "'none'");
        assert_eq!(directive(&p, "object-src"), "'none'");
        assert_eq!(directive(&p, "base-uri"), "'none'");
    }

    /// **`AE-1`.** The code axis is a declaration, so it must be *off* by
    /// default and *on* only for the app that said so — and it must not touch
    /// the network axis in either direction.
    ///
    /// The population is `iade` and `runner` (2/52, measured — both
    /// `(0, eval)(String(m.code))`, both also declaring `connect: "any"`, which
    /// is why `B-58` has to say so in words).
    #[test]
    fn eval_is_granted_only_to_an_app_that_declared_it_and_grants_nothing_else() {
        let (_, sources) = one_script();
        let declared = Requires { eval: true, ..Requires::NONE };
        let plain = csp_for(
            &Reach::DENY,
            &Requires::NONE,
            &ScriptSources::for_release(&Requires::NONE, &sources),
        );
        let asked =
            csp_for(&Reach::DENY, &declared, &ScriptSources::for_release(&declared, &sources));

        assert!(!directive(&plain, "script-src").split(' ').any(|t| t == EVAL_TOKEN), "{plain}");
        assert!(
            directive(&asked, "script-src").split(' ').any(|t| t == EVAL_TOKEN),
            "an app that declared x-eval did not get {EVAL_TOKEN}: {asked}"
        );

        // ⭐ **The declaration changes the SHAPE, not only the token** — that is
        // amendment 1. The plain app's scripts are pinned to what it ships; the
        // declaring app's are unpinned, which is the capability it asked for.
        assert_eq!(directive(&plain, "script-src"), sources[0], "{plain}");
        assert_eq!(
            directive(&asked, "script-src"),
            format!("{SCRIPT_UNPINNED} {EVAL_TOKEN}"),
            "{asked}"
        );
        assert!(ScriptSources::for_release(&declared, &sources).provides_eval());
        assert!(!ScriptSources::for_release(&Requires::NONE, &sources).provides_eval());

        // The NETWORK axis is untouched in both directions. A code grant that
        // also widened a network kind is the failure this asserts against, and
        // it is the whole reason `Requires` is not a field of `Reach`.
        for kind in KINDS {
            assert_eq!(
                directive(&asked, kind),
                directive(&plain, kind),
                "granting eval widened {kind}:\n  plain: {plain}\n  asked: {asked}"
            );
        }
        assert_eq!(
            directive(&asked, "worker-src"),
            directive(&plain, "worker-src"),
            "eval is not a worker grant"
        );
        assert!(Requires::NONE.is_plain());
        assert!(!declared.is_plain());
    }

    /// ⛔⛔ **Amendment 1, as a gate: the floor we shipped until 2026-11-03
    /// PROVIDED `eval` while refusing `'unsafe-eval'` by name.**
    ///
    /// *"`eval` is **any** script source that runs code the release does not
    /// contain: `'unsafe-eval'`, unpinned `'unsafe-inline'`, or a `blob:` /
    /// `data:` script source."* So the capability is a property of the SHAPE,
    /// and a host that reports it off the token reports a boundary it does not
    /// have. We found the hole from one end (`A-109`, the `blob:` worklet);
    /// arch ruled the whole class.
    ///
    /// The probe measures the same statement in two real engines: under the old
    /// floor `eval-string` is refused and `inline-injected` is admitted — the
    /// same capability, one arm green and one arm red.
    #[test]
    fn the_capability_is_the_shape_and_not_the_token() {
        // Neither of these names `'unsafe-eval'`, and both hand the payload a
        // way to run code it does not contain.
        assert!(ScriptSources::Unpinned.provides_eval());
        assert!(ScriptSources::legacy_catalog_cutover(&[]).provides_eval());
        // The conformant floor is the only shape that does not.
        assert!(!NO_SCRIPTS.provides_eval());
        let (_, sources) = one_script();
        assert!(!ScriptSources::Pinned { hashes: &sources, own_modules: false }.provides_eval());

        // …and the old floor's string is still reachable, exactly once, from the
        // one shape that is allowed to emit it.
        let unpinned = csp_for(&Reach::DENY, &Requires::NONE, &ScriptSources::Unpinned);
        assert_eq!(directive(&unpinned, "script-src"), SCRIPT_UNPINNED);
    }

    /// A payload with no scripts at all gets a `script-src` that runs nothing —
    /// and `'none'` is emitted **only** when it would otherwise be empty,
    /// because `'none'` beside another source is a token engines disagree
    /// about.
    #[test]
    fn a_payload_with_no_scripts_denies_rather_than_omitting_the_directive() {
        let p = csp_for(&Reach::DENY, &Requires::NONE, &NO_SCRIPTS);
        assert_eq!(directive(&p, "script-src"), "'none'", "{p}");

        let wasm = csp_for(&Reach::DENY, &Requires { wasm: true, ..Requires::NONE }, &NO_SCRIPTS);
        assert_eq!(
            directive(&wasm, "script-src"),
            WASM_TOKEN,
            "'none' must not sit beside a capability token: {wasm}"
        );
    }

    /// The policy and the document it travels with are derived from the **same
    /// value**. A policy pinned to a different document refuses everything, and
    /// the only structural defence is that one function holds both.
    #[test]
    fn the_pinned_policy_covers_the_document_it_is_injected_into() {
        use crate::domain::apps::app_sandbox::AppDelivery;
        let (html, sources) = one_script();
        let out = policed_document(
            &AppDelivery::Srcdoc,
            html,
            &Reach::DENY,
            &Requires::NONE,
            ScriptPosture::Declared,
        );
        assert!(out.contains(&sources[0]), "the policy does not carry the payload's hash: {out}");
        // And the injected `<meta>` did not change the script it pins — the
        // hash of the policed document's own script is still the one in it.
        assert_eq!(crate::domain::apps::script_pin::script_source_list(&out), sources, "{out}");
    }

    /// ⛔ **R5 / APP-19, the whole vocabulary.** *"A host **[MUST NOT]** provide
    /// … a `requires` capability that the release did not declare."* Each of
    /// §5.1's three words turns on exactly its own token, and a release that
    /// declared nothing gets none of them — which is the assertion that would
    /// have to be deliberately deleted to make any of these ambient again, as
    /// `wasm` and `worker` were until 2026-11-03.
    #[test]
    fn a_release_that_declared_nothing_gets_no_code_capability() {
        let (_, sources) = one_script();
        let pinned = ScriptSources::Pinned { hashes: &sources, own_modules: false };
        let none = csp_for(&Reach::DENY, &Requires::NONE, &pinned);
        assert!(!none.contains(EVAL_TOKEN), "{none}");
        assert!(!none.contains(WASM_TOKEN), "{none}");
        assert_eq!(directive(&none, "worker-src"), "'none'", "{none}");
        // ⭐ And the `eval` capability in the shape amendment 1 defines it —
        // not the token. This is the line that would have to be deleted to
        // make the old floor come back. ⚠ Scoped to `script-src`: `style-src`
        // keeps `'unsafe-inline'` and always will (52/52 bundles are inline
        // style, and a style is not code).
        assert!(!directive(&none, "script-src").contains("'unsafe-inline'"), "{none}");
        assert!(!directive(&none, "script-src").split(' ').any(|t| t == "blob:"), "{none}");
        assert!(!ScriptSources::for_release(&Requires::NONE, &sources).provides_eval());

        // One word at a time: each grants its own and nothing else. APP-19 is
        // the two-release form of this — one requiring `wasm`, one not, each
        // compiling WebAssembly.
        let wasm = csp_for(&Reach::DENY, &Requires { wasm: true, ..Requires::NONE }, &pinned);
        assert!(directive(&wasm, "script-src").split(' ').any(|t| t == WASM_TOKEN), "{wasm}");
        assert!(!wasm.contains(EVAL_TOKEN), "{wasm}");
        assert_eq!(directive(&wasm, "worker-src"), "'none'", "wasm is not worker: {wasm}");

        let worker = csp_for(&Reach::DENY, &Requires { worker: true, ..Requires::NONE }, &pinned);
        assert_eq!(directive(&worker, "worker-src"), WORKER_SRC_GRANTED, "{worker}");
        assert!(!worker.contains(WASM_TOKEN), "worker is not wasm: {worker}");
        // ⚠ Replaced, not widened: a policy reading `'none' blob:` is a dead
        // token beside a denial, and whether an engine honours the pair is not
        // a thing to find out in production.
        assert!(
            !directive(&worker, "worker-src").contains("'none'"),
            "the worker grant was appended to a denial instead of replacing it: {worker}"
        );

        // All three, and the network axis still untouched in every arm.
        let all = csp_for(
            &Reach::DENY,
            &Requires { eval: true, wasm: true, worker: true },
            &ScriptSources::Unpinned,
        );
        for kind in KINDS {
            assert_eq!(directive(&all, kind), LOCAL, "a code grant widened {kind}: {all}");
        }
        assert!(!Requires { wasm: true, ..Requires::NONE }.is_plain());
        assert!(!Requires { worker: true, ..Requires::NONE }.is_plain());
    }

    /// ⏳ **The cutover, and the thing it must not break.** A catalog that
    /// cannot say `wasm` or `worker` has them read as declared
    /// ([`Requires::granted_for_deployed`]) — **6 worker apps and 5 wasm apps
    /// are what this gate stands in for**, because withholding them from a
    /// catalog that could not declare them takes them dark with nothing to turn
    /// them back on.
    ///
    /// ⚠ It asserts the widening is **exactly two words wide**: it must not
    /// become a second floor.
    ///
    /// ⚠ **This is now the `PreCodeCapabilities` arm only** — the other arm's
    /// gate is [`a_catalog_that_declares_the_words_is_taken_at_its_word`](tests),
    /// and the pair is the whole of `B-82`.
    #[test]
    fn the_legacy_catalog_cutover_grants_wasm_and_worker_and_nothing_else() {
        let cut = Requires::NONE.granted_for_deployed(CatalogVocabulary::PreCodeCapabilities);
        assert_eq!(cut, Requires { eval: false, wasm: true, worker: true });
        // It does not invent the one word a legacy catalog CAN carry.
        assert!(!cut.eval, "the cutover granted eval, which `x-eval` is for");
        assert_eq!(
            Requires { eval: true, ..Requires::NONE }
                .granted_for_deployed(CatalogVocabulary::PreCodeCapabilities),
            Requires { eval: true, wasm: true, worker: true },
            "the cutover dropped a declaration it found"
        );

        let (_, sources) = one_script();
        let p = csp_for(&Reach::DENY, &cut, &ScriptSources::legacy_catalog_cutover(&sources));
        assert!(directive(&p, "script-src").split(' ').any(|t| t == WASM_TOKEN), "{p}");
        assert_eq!(directive(&p, "worker-src"), WORKER_SRC_GRANTED, "{p}");
        assert!(!p.contains(EVAL_TOKEN), "{p}");
    }

    /// ⭐⭐ **`B-82`'s gate, and the one that fails if the widening ever goes
    /// back to being unconditional.**
    ///
    /// Once a producer's build can say `wasm`/`worker`, **silence is the
    /// publisher saying no** — so a declaring catalog's non-declaring apps get
    /// nothing, which is the whole point: 49 of 55 stop being granted two
    /// capabilities they never asked for, and the grant finally equals the
    /// declaration (`AP81`'s surface stops having a gap to report).
    #[test]
    fn a_catalog_that_declares_the_words_is_taken_at_its_word() {
        let v = CatalogVocabulary::DeclaresCodeCapabilities;

        // The 49: declared nothing, granted nothing.
        assert_eq!(
            Requires::NONE.granted_for_deployed(v),
            Requires::NONE,
            "a declaring catalog's silent app was widened anyway"
        );
        // …and the CSP has neither token, which is the fact that matters.
        let (_, sources) = one_script();
        let p = csp_for(
            &Reach::DENY,
            &Requires::NONE.granted_for_deployed(v),
            &ScriptSources::legacy_catalog_cutover(&sources),
        );
        assert!(
            !directive(&p, "script-src").split(' ').any(|t| t == WASM_TOKEN),
            "'wasm-unsafe-eval' granted to an app that declared nothing: {p}"
        );

        // The 6: declared, granted, and not widened past what they said.
        for declared in [
            Requires { wasm: true, ..Requires::NONE },
            Requires { worker: true, ..Requires::NONE },
            Requires { eval: true, wasm: true, worker: true },
        ] {
            assert_eq!(
                declared.granted_for_deployed(v),
                declared,
                "a declaring catalog's entry was not minted at its word"
            );
        }
    }

    /// ⭐ **The derivation, in both directions** — and `eval` deliberately does
    /// not count toward it.
    ///
    /// ⛔ The `eval`-only case is the one that matters: `x-eval` predates
    /// `AP-16` by months, so a catalog declaring only `eval` proves **nothing**
    /// about whether it could have said the other two. Counting it would read
    /// the oldest catalogs we hold as the newest and narrow exactly the profiles
    /// that cannot re-fetch.
    #[test]
    fn the_catalog_vocabulary_is_derived_and_eval_alone_does_not_prove_it() {
        let none = [Requires::NONE, Requires::NONE];
        assert_eq!(CatalogVocabulary::of(none.iter()), CatalogVocabulary::PreCodeCapabilities);

        let eval_only = [Requires { eval: true, ..Requires::NONE }, Requires::NONE];
        assert_eq!(
            CatalogVocabulary::of(eval_only.iter()),
            CatalogVocabulary::PreCodeCapabilities,
            "x-eval predates AP-16 and must not be read as the new vocabulary"
        );

        // One declarer anywhere in the population is enough — which is why the
        // population has to be the publisher's whole build and not one set.
        for other in [
            Requires { wasm: true, ..Requires::NONE },
            Requires { worker: true, ..Requires::NONE },
        ] {
            let mixed = [Requires::NONE, other, Requires::NONE];
            assert_eq!(
                CatalogVocabulary::of(mixed.iter()),
                CatalogVocabulary::DeclaresCodeCapabilities,
                "{other:?}"
            );
        }

        // An empty catalog cannot demonstrate anything, and the safe reading is
        // the widening — it has no entries to widen, so this costs nothing and
        // keeps the function total.
        assert_eq!(
            CatalogVocabulary::of(std::iter::empty()),
            CatalogVocabulary::PreCodeCapabilities
        );
    }

    /// ⏳ **The cutover's SHAPE half, and what it does and does not take away.**
    ///
    /// A legacy `app/app-catalog` entry's payload is pinned to its own scripts
    /// **plus `blob:`** — because 27 of 52 bundles load the SDK recorder
    /// worklet from a `blob:` URL and no legacy entry can declare it, while
    /// nothing in the corpus needs unpinned inline (the measurement is on
    /// [`ScriptSources::legacy_catalog_cutover`]).
    ///
    /// ⚠ It is therefore **still `eval`** by amendment 1, and
    /// [`ScriptSources::provides_eval`] says so — which is what a conformance
    /// note has to be written from, rather than from the absence of
    /// `'unsafe-eval'`.
    #[test]
    fn the_legacy_cutover_pins_the_payload_and_keeps_only_the_module_source() {
        let (_, sources) = one_script();
        let cut = ScriptSources::legacy_catalog_cutover(&sources);
        let p = csp_for(
            &Reach::DENY,
            &Requires::NONE.granted_for_deployed(CatalogVocabulary::PreCodeCapabilities),
            &cut,
        );
        let script = directive(&p, "script-src");

        assert!(script.contains(&sources[0]), "the payload's own script is not pinned: {p}");
        assert!(
            script.split(' ').any(|t| t == "blob:"),
            "the worklet module source is gone — 27 bundles record through it: {p}"
        );
        assert!(
            !script.contains("'unsafe-inline'"),
            "the cutover must not keep the UNPINNED shape: it is the half that costs nothing \
             to take away (both bundles that inject a script element already refuse it in \
             their own policy): {p}"
        );
        // Honest about what it still is.
        assert!(cut.provides_eval());
    }

    /// `'self'` is inert in an opaque origin, so naming it would be a grant
    /// that reads as one and denies in fact — the `allow="screen-wake-lock"`
    /// trap, one mechanism over.
    #[test]
    fn the_policy_never_names_self_because_an_opaque_origin_has_none() {
        let r = Reach { connect: Some(Origins::Any), image: listed(&["https://x.test"]), ..Reach::DENY };
        let p = csp_for(&r, &Requires::NONE, &NO_SCRIPTS);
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
        let pinned = include_str!("../../../tools/e2e/csp-probe/policy-deny.txt").trim();
        assert_eq!(
            csp_for(&Reach::DENY, &Requires::NONE, &NO_SCRIPTS),
            pinned,
            "the derived default policy and the probe's pinned copy have drifted — \
             update tools/e2e/csp-probe/policy-deny.txt in this commit"
        );
        // …and the one transformation the probe performs on it, for the
        // granted-origin scenario. If this stops holding, the probe's S2 is
        // measuring a policy `csp_for` would never emit.
        let granted = Reach { connect: listed(&["http://127.0.0.1:8702"]), ..Reach::DENY };
        assert_eq!(
            csp_for(&granted, &Requires::NONE, &NO_SCRIPTS),
            pinned.replace(
                "connect-src data: blob:;",
                "connect-src data: blob: http://127.0.0.1:8702;"
            ),
            "the probe splices a granted origin into the pinned policy; csp_for no longer \
             agrees with that splice"
        );
        // …and every splice the probe performs on the SCRIPT axis. Each is a
        // transformation on the pinned text, asserted here so a scenario cannot
        // end up measuring a policy `csp_for` would never emit — the failure
        // this whole two-file contract exists to prevent.
        //
        // ⭐ The probe's own hash is not knowable here (it is the digest of the
        // probe's script), so the splices are asserted with a stand-in source:
        // what is pinned is the SHAPE of each substitution, which is the part a
        // scenario can get wrong.
        let h = vec!["'sha256-PROBE'".to_string()];
        assert_eq!(
            csp_for(&Reach::DENY, &Requires::NONE, &ScriptSources::Pinned {
                hashes: &h,
                own_modules: false,
            }),
            pinned.replace("script-src 'none';", "script-src 'sha256-PROBE';"),
            "the probe splices its own script's hash into the pinned policy (every scenario \
             needs it, or the frame does not run at all); csp_for no longer agrees"
        );
        assert_eq!(
            csp_for(&Reach::DENY, &Requires { eval: true, ..Requires::NONE }, &ScriptSources::Unpinned),
            pinned.replace("script-src 'none';", "script-src 'unsafe-inline' blob: 'unsafe-eval';"),
            "the probe splices the eval grant into the pinned policy; csp_for no longer \
             agrees with that splice"
        );
        assert_eq!(
            csp_for(
                &Reach::DENY,
                &Requires::NONE.granted_for_deployed(CatalogVocabulary::PreCodeCapabilities),
                &ScriptSources::legacy_catalog_cutover(&h)
            ),
            pinned
                .replace("script-src 'none';", "script-src 'sha256-PROBE' blob: 'wasm-unsafe-eval';")
                .replace("worker-src 'none';", "worker-src blob:;"),
            "the probe splices the legacy-catalog cutover posture (what the live corpus runs \
             under) into the pinned policy; csp_for no longer agrees with that splice"
        );
        // The WIDEST policy this host can emit — the probe's S6, the arm the
        // desktop shell is measured against.
        assert_eq!(
            csp_for(
                &Reach::DENY,
                &Requires { eval: true, wasm: true, worker: true },
                &ScriptSources::Unpinned
            ),
            pinned
                .replace(
                    "script-src 'none';",
                    "script-src 'unsafe-inline' blob: 'wasm-unsafe-eval' 'unsafe-eval';"
                )
                .replace("worker-src 'none';", "worker-src blob:;"),
            "the probe's S6 splices the WIDEST policy we emit; csp_for no longer agrees — and \
             a shell gate computed from a narrower arm stops asking about what it dropped"
        );
        // ⛔ And the OLD floor, which the probe keeps as S10 to measure
        // amendment 1's defect. It is spelled from this module's own constant,
        // so *"the floor used to be this"* cannot drift into a policy we never
        // shipped.
        assert_eq!(
            csp_for(&Reach::DENY, &Requires::NONE, &ScriptSources::Unpinned),
            pinned.replace("script-src 'none';", &format!("script-src {SCRIPT_UNPINNED};")),
            "the probe's S10 is the floor this host shipped until 2026-11-03; the unpinned \
             shape no longer spells it"
        );
    }

    /// The tier that inlines its payload gets the policy; the tier that serves
    /// one from a URL has no carrier for it. A future payload kind delivered by
    /// URL inherits that limit, which is why this is a gate and not a comment.
    #[test]
    fn only_the_inlined_tier_can_carry_a_policy() {
        use crate::domain::apps::app_sandbox::AppDelivery;
        let html = "<!doctype html>\n<html><head><meta charset=\"utf-8\"></head><body>b</body></html>";
        let inlined = policed_document(
            &AppDelivery::Srcdoc,
            html,
            &Reach::DENY,
            &Requires::NONE,
            ScriptPosture::Declared,
        );
        assert!(inlined.contains("Content-Security-Policy"), "{inlined}");
        assert!(inlined.contains("default-src 'none'"), "{inlined}");

        let served = policed_document(
            &AppDelivery::Src("index.html?app-host=x".into()),
            html,
            &Reach::DENY,
            &Requires::NONE,
            ScriptPosture::Declared,
        );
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
            serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json"))
                .expect("src-tauri/tauri.conf.json does not parse");
        let page = conf["app"]["security"]["csp"].as_str().expect(
            "app.security.csp is gone from src-tauri/tauri.conf.json — if the shell has \
             stopped sending a page policy then this gate is moot and should be deleted \
             deliberately, in the commit that stops it",
        );
        // ⚠ **The WIDEST policy this host actually emits, not the narrowest.**
        // On 2026-11-03 the floor stopped granting `wasm` and `worker` (R5), so
        // a gate reading `Requires::NONE` would have quietly stopped asking the
        // shell for `'wasm-unsafe-eval'` and `worker-src blob:` — and the
        // desktop would have gone on revoking them for the 14 apps that get
        // them, with this gate green. **A gate on an intersection must be
        // computed from the widest arm**, or narrowing the other arm weakens
        // the gate instead of failing it.
        // ⚠ …and the widest arm is now the **shape** too, not only the three
        // words: the widest `script-src` this host emits is the UNPINNED one
        // (what an `eval` declaration buys). A gate computed from the pinned
        // shape would stop asking the shell for `'unsafe-inline'` and `blob:`
        // on the day the floor started pinning — and the desktop would revoke
        // them for every declaring app, green. Second instance of the same
        // lesson that added `Requires { eval, wasm, worker }` below it.
        let floor = csp_for(
            &Reach::DENY,
            &Requires { eval: true, wasm: true, worker: true },
            &ScriptSources::Unpinned,
        );

        // Every local source the floor grants must survive the intersection.
        // `'none'` is a denial and grants nothing, so it is not a requirement.
        //
        // ⚠ `font-src` joined this list on 2026-11-03 **because it started
        // granting** (`AE-2`). It was absent while it said `'none'`, which was
        // correct then and would have been a hole the moment the floor widened:
        // the shell shipped `font-src 'self' data:` — no `blob:` — so a
        // `blob:` font would have been revoked on the desktop only, which is
        // the exact six-capability failure this gate was written for, arriving
        // a seventh time. **A kind that changes from denying to granting has to
        // be added here in the same commit.**
        for kind in [
            "script-src",
            "style-src",
            "worker-src",
            "font-src",
            "connect-src",
            "img-src",
            "media-src",
        ] {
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

        // The same argument for the CODE axis: `Requires::eval` is a grant the
        // host can make, so the shell must not be the thing that refuses it.
        // (It already carries the token — this is here so that stays true, and
        // so a shell policy tightened for a good reason fails loudly instead of
        // dimming IADE and Runner on one delivery.)
        assert!(
            page_allows(page, "script-src", EVAL_TOKEN),
            "the desktop shell's page policy does not allow {EVAL_TOKEN} for script-src: an app \
             granted the eval capability (x-eval → Requires::eval) would be refused in the \
             desktop app only, and its console would simply stop working.\n  shell: {page}"
        );
    }

    /// The SPA shell's own page policy, out of the shipped `index.html`.
    ///
    /// ⚠ A second two-file contract with no compiler on either end, like the
    /// routing mirror and the frame wedge: the subject is an HTML attribute and
    /// the claim about it is here. `include_str!` is what makes the pair
    /// inseparable — delete the tag and these gates fail, which is the point.
    fn browser_page_policy() -> &'static str {
        const HTML: &str = include_str!("../../../index.html");
        const OPEN: &str = "<meta http-equiv=\"Content-Security-Policy\" content=\"";
        let Some(start) = HTML.find(OPEN).map(|i| i + OPEN.len()) else {
            panic!(
                "index.html no longer carries a `<meta http-equiv=\"Content-Security-Policy\">` \
                 tag. That tag is the ONLY thing stopping an embedded app from navigating its \
                 own frame to an arbitrary origin with no reach granted — measured live in both \
                 engines, csp-probe arm N1. If it was removed deliberately, remove these gates \
                 in the same commit and say what replaced them."
            )
        };
        let rest = &HTML[start..];
        &rest[..rest.find('"').expect("the CSP meta tag's content attribute is unterminated")]
    }

    /// ⛔⛔ **The two deliveries must agree on where an app frame may navigate.**
    ///
    /// The desktop shell carried `frame-src 'self' blob:` from the day it
    /// shipped and the browser carried nothing, so the self-navigation channel
    /// was **open in one delivery and closed in the other for months**, and no
    /// instrument compared them. That is the six-capability defect above read
    /// in the other direction — same two files, same missing comparison — and
    /// this is the gate that makes the pair a contract instead of a
    /// coincidence.
    ///
    /// ⚠ Equality, not compatibility. Two policies that merely both deny
    /// *enough* would let the deliveries drift until an app behaves differently
    /// on the desktop than in the browser, which is the one outcome this whole
    /// area keeps producing. If a delivery ever genuinely needs a different
    /// boundary, that is a deliberate change with a reason, and it fails here
    /// first.
    #[test]
    fn both_deliveries_agree_on_the_frame_navigation_boundary() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json"))
                .expect("src-tauri/tauri.conf.json does not parse");
        let shell = conf["app"]["security"]["csp"]
            .as_str()
            .expect("app.security.csp is gone from src-tauri/tauri.conf.json");
        let browser = browser_page_policy();
        assert_eq!(
            directive(browser, "frame-src"),
            directive(shell, "frame-src"),
            "the two deliveries disagree about where an embedded app frame may navigate.\n  \
             browser (index.html): {browser}\n  desktop (tauri.conf.json): {shell}\n\
             A frame's own policy cannot stop it navigating itself and `sandbox` blocks only \
             TOP-level navigation, so the embedder's `frame-src` is the whole boundary — and a \
             delivery missing it is a delivery where any app exfiltrates by assigning \
             `location`, with no reach granted (measured, csp-probe N1, both engines)."
        );
    }

    /// ⚠⚠ **The browser page policy carries `frame-src` and nothing else.**
    ///
    /// A page policy INTERSECTS with each app frame's, so every directive added
    /// to `index.html` is a capability removed from all 52 apps — and it fails
    /// invisibly, in the app, pointing at the app. The shell has already done
    /// this once, to six capabilities at once.
    ///
    /// `frame-src` is uniquely safe to add alone because **nothing falls back
    /// to it**: with no `default-src` in the policy there is no chain for
    /// `connect-src`, `script-src`, `img-src` or the rest to resolve through,
    /// so the frame's own policy stays the only one that decides them. That is
    /// a reading of CSP 3 §6.1 until an engine agrees, and arms `S11`/`S12`
    /// are an engine agreeing — twice, with zero narrowing moves.
    ///
    /// ⇒ **Adding a second directive here is a security-tier change for three
    /// surfaces at once** (apps, content documents, the L5 payload). Measure it
    /// in `make csp-probe` and widen this gate deliberately.
    #[test]
    fn the_browser_page_policy_carries_only_the_navigation_boundary() {
        let policy = browser_page_policy();
        let names: Vec<&str> = policy
            .split(';')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| d.split_whitespace().next().unwrap_or(d))
            .collect();
        assert_eq!(
            names,
            vec!["frame-src"],
            "index.html's page policy has grown past the navigation boundary: {policy:?}\n\
             A page policy intersects with every app frame's, so each extra directive here \
             silently REVOKES that capability for all 52 apps — the shell did exactly this to \
             six of them (`blob:` script, worker, worklet, image, fetch, and all media) and \
             nothing in any app pointed at the page. If the new directive is intended, measure \
             it with `make csp-probe` (compare S11/S12 against S1/S2 probe for probe) and widen \
             this assertion with the measurement in the commit message."
        );
    }

    /// The boundary must still admit the frames this host legitimately mounts —
    /// otherwise closing the channel would blank two surfaces instead.
    ///
    /// Two schemes, each with exactly one caller: `'self'` is the L5
    /// [`AppDelivery::Src`](crate::domain::apps::app_sandbox::AppDelivery) payload served from
    /// under `dist/`, and `blob:` is the content-site document frame
    /// (`dom::content_site::mount_document_blob`, which is `blob:` rather than
    /// `srcdoc` because a paper's 1,408 fragment anchors need a base URL of
    /// their own). An `about:srcdoc` child — every third-party app, and IADE's
    /// nested preview — is a local scheme and is not governed at all, measured
    /// in both engines, which is why the corpus is untouched by this line.
    #[test]
    fn the_navigation_boundary_admits_every_frame_surface_this_host_mounts() {
        let frame_src = directive(browser_page_policy(), "frame-src");
        for (token, surface) in [
            ("'self'", "the L5 AppDelivery::Src payload under dist/"),
            ("blob:", "the content-site document frame (mount_document_blob)"),
        ] {
            assert!(
                frame_src.split_whitespace().any(|t| t == token),
                "the frame navigation boundary ({frame_src:?}) no longer admits {token}, which \
                 is {surface}. Closing the self-navigation channel must not blank a surface we \
                 mount ourselves — if that caller is gone, drop the token and this row together."
            );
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
