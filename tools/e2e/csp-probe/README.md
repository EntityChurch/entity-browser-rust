# `csp-probe` — is the app frame's network policy actually enforced, and can the frame leave?

```bash
make e2e-grid GRID_PORT=4455                       # a correct node, not an old one
make csp-probe WEBDRIVER=http://localhost:4455     # firefox
make csp-probe WEBDRIVER=http://localhost:4465 CSP_BROWSER=chrome
```

⚠ **A Chrome grid is not what `make e2e-grid` builds** — that target is pinned
to a Firefox image. Override both the image and the name, and mind that
`GRID_PORT` claims **three** ports (`N`, `N-1`, `N-2`) for the event bus, so
`4466` and `4465` cannot both be grids:

```bash
make e2e-grid GRID_PORT=4476 GRID_NAME=e2e-chrome-4476 \
  SELENIUM_IMAGE=docker.io/selenium/standalone-chrome:latest
make csp-probe WEBDRIVER=http://localhost:4476 CSP_BROWSER=chrome
```

**WebKitGTK — the engine the desktop app runs** — has no WebDriver in the probe image, so
`make csp-probe-webkit` drives it in-process through WebKit's JS API (`memory_probe.WebKitGtk`)
under Xvfb, with no grid at all. Same scenarios, same verdict; only `wd()` and `pause()` differ.
First run 2026-12-06 (WebKitGTK 2.50.6): `B-290`, `B-291`.

`make test` gates the **derivation** (`src/domain/apps/app_reach.rs`). Only an engine can say
whether it honours a `<meta http-equiv>` policy inside a **sandboxed,
opaque-origin `srcdoc`** frame — the delivery every third-party app takes. This
asks it, over three origins the probe serves itself, and reads the engine's own
`securitypolicyviolation` events so a denial is never *inferred* from a failure
that could have had another cause.

Exit **0** every check passed · **1** a check failed · **2 INCONCLUSIVE** — the
control arm did not hold, so the run measured the rig.

## ⛔⛔ Measured 2026-11-04 — a release cannot SHIP a worker without a per-release ORIGIN (`APP-25` / `APP-28`)

Arms **`W1`–`W4`**, Firefox 149 and Chrome, **identical verdicts, control
holding.** DRAFT 4 §1 states the platform fact and says it is measured nowhere,
and that *"one platform fact decides your design"*. It does, and this is it.

| arm | document | `location.origin` | **effective origin** | `new Worker(<file at B>)` |
|---|---|---|---|---|
| `W1` control | `srcdoc`, sandboxed | `null` | OPAQUE | ✅ allowed — but it is a `blob:` worker, which DRAFT 4 §5.1 rules is `eval` |
| `W2` | `srcdoc`, sandboxed | `null` | OPAQUE | ⛔ blocked |
| `W3` | served from **B**, `allow-same-origin` | `http://…:8702` | **REAL** | ✅ **allowed — the shipped worker ran** |
| `W4` | served from **B**, **no** `allow-same-origin` | `http://…:8702` | OPAQUE | ⛔ blocked |

⇒ **A shipped worker needs the document's EFFECTIVE origin to be real.** `W3`
and `W4` are the same URL, the same worker file, the same `worker-src` — only
`allow-same-origin` differs. So §5.2's file set **cannot be both
opaque-sandboxed and run a worker**, and `worker` costs a **per-release origin**
plus `allow-same-origin`: the isolation argument then rests *entirely* on that
origin being release-scoped, because `allow-same-origin` against *our* origin is
the hole arch's own review caught in its first draft (a publisher's HTML with
every app's saves in reach).

⚠⚠ **And that is a DEPLOYMENT cost, not a code change — with a delivery
asymmetry we have just been bitten by once.** A per-release origin in the
desktop shell is a registered scheme we control; in a browser deployment it is a
wildcard subdomain per release, which many static hosts do not offer. So
`worker` may be implementable on the desktop and not in the browser.

⚠ **`location.origin` IS NOT AN OPACITY WITNESS**, and the pair's conclusion
would have been unmeasured without noticing: `W4` reports
`location.origin === "http://…:8702"` — the URL's origin — while its effective
origin is opaque. Only `srcdoc` reports `"null"`. The witness is **same-origin
storage**, which throws `SecurityError` in an opaque origin and answers in a
real one; that is what the `effective` column above is.

⚠ **A second limit, ours and separate from the platform's:**
`app_reach::WORKER_SRC_GRANTED` is `blob:` **only**, so our `worker-src` cannot
name a shipped worker's URL at all. These arms splice past it deliberately. Even
if the platform said yes, the policy derivation would still refuse — two
findings, not one.

One engine difference, and a second instance of this rig's standing
observation: a cross-origin worker script **throws synchronously** in Chrome
(`SecurityError: Failed to construct 'Worker': Script at 'http://…' cannot be
accessed from origin 'null'`) and reports via **`onerror`** in Firefox. Key on
both roads, as `W_PROBES` does.

## ⛔⛔ Measured 2026-11-04 — the app frame could LEAVE, and the two deliveries disagreed

Arms **`N1`–`N4`**, Firefox 149 and Chrome, **identical verdicts, control
holding, exit 0.** Against `index.html`'s page policy and
`src-tauri/tauri.conf.json`'s, both read from the shipped files.

Every directive in `src/domain/apps/app_reach.rs` governs what an app **loads**. None of
them governs where it **goes**, and a frame's own policy cannot: the policy that
governs a nested context's navigation is the **embedder's**. `sandbox` does not
cover it either — it blocks *top-level* navigation, and this is the frame
navigating itself.

| arm | page policy | result |
|---|---|---|
| **`N1` control** | none — the browser SPA as it shipped | ⛔ **the bytes got out.** `/exfil?secret=…` arrived at an origin the app was never granted, while its `fetch` to that same origin was blocked |
| `N2` | `frame-src 'self' blob:` (from `index.html`) | **blocked**, engine names `frame-src` |
| `N3` | the desktop shell's own string (from `tauri.conf.json`) | **already closed, and always had been** |
| `N4` | the fix | a hash router still works; the document survives. `pushState` throws `SecurityError` — an opaque origin has no URL to push, **not** a CSP effect |

⭐ **`N3` is the finding.** The desktop shell has carried `frame-src 'self'
blob:` since it shipped — for frame *loading*, by a hardening instinct, with no
connection to this channel — so the hole was open in the browser and closed on
the desktop the whole time, and nobody had compared the two deliveries on this
directive. It is the six-capability defect of 2026-11-01 read backwards: *the
intersection of our two deliveries is a surface, and nobody owned it.*

**What the fix costs, measured over the 57 bundles in `entity-apps` `4fb9e9f3`:**

| | count | what happens now |
|---|---|---|
| bundles that self-navigate in code | **0 of 57** | nothing. All `location.*` hits are false positives: a popup in `alpine`, a DOCX `var location` in `doc-converter`/`wordsmith`, `String.replace` on a CFB property named `location` in `doc-converter`/`spreadsheets` |
| bundles with a plain external `<a href>` | **4 of 57** | all four are **the same Leaflet attribution credit**. Before: the click replaced the running app with `leafletjs.com` and only our chrome could get back. After: a dead click, app intact — **strictly better**, and the only user-visible change in the corpus |
| bundles calling `window.open` | 3 of 57 | unchanged; already dark (no `allow-popups`) |
| catalogued apps routing by hash/`pushState` | **0** | measured anyway (`N4`) — the one that does is entity-apps' preview shell, not a catalogued app |

⚠ **Arms `S11`/`S12` are why the fix is one directive and not a tidy one.** A
page policy *intersects* (finding 4 below), so each extra directive in
`index.html` revokes that capability for all 52 apps. `frame-src` is uniquely
safe alone because **nothing falls back to it** when no `default-src` is
present. `S11` re-measures the pinned floor and `S12` a granted origin under the
shipped page policy, probe for probe: **zero narrowing moves in either engine.**

⚠ **Only a NARROWING move is a failure in that comparison**, and that is the
mechanism rather than a tolerance: an intersecting policy cannot *grant*, so a
`blocked → allowed` move cannot have been caused by the directive under test.
Measured 2026-11-04, Firefox: `font-data` read `blocked` in S1 and `allowed` in
S11 under byte-identical policies, while S2/S12 had it `allowed` both times. The
arm's own doc already disowns its load result (`document.fonts.load` resolves
either way; the stub's base64 is not a parseable font) — **the `font-src`
violation count is its verdict**, and that is what the gate compares.

## Measured 2026-10-20 — Firefox 149.0.2 and Chrome (Selenium standalone)

Against `(c1821355, 2166d1e)`. The corpus figures the policy's floor is built
from are the **37 apps `entity-apps` master @ `d078c4ad` catalogues**, not the
38 `.html` files in its `dist/` — one of those is their preview shell.

**Both engines, identical verdicts, 10 of 10 checks, control holding.**

| | Firefox 149 | Chrome |
|---|---|---|
| S1 `Reach::DENY` denies `connect` / `image` / `media` | blocked ×3 | blocked ×3 |
| S1 the floor still runs the app (inline script, blob image, wasm, blob worker) | ran / allowed ×3 | ran / allowed ×3 |
| S2 a granted origin is reached | allowed | allowed |
| S2 an ungranted origin is not | blocked | blocked |
| S2 **a `connect` grant is not an `image` grant** | blocked | blocked |
| S3 page `connect-src 'none'` over a frame granted B | **blocked** | **blocked** |
| S4 **control** — no frame policy, ungranted origin | **allowed** | **allowed** |
| S5 report-only via `<meta>` — blocked? reported? | no / **0** | no / **0** |

### The four findings that are about the platform, not about us

1. **It works.** A `<meta>` policy is enforced in a sandboxed opaque-origin
   `srcdoc` frame in both engines, per element kind, with the engine naming the
   directive. §7's per-kind design is enforceable as written.
2. **S4 is the one that should worry a reader: today's shipped frame reaches
   anything.** The control is not a formality — it is the pre-policy behaviour,
   measured.
3. **There is no report-only mode on this road, so there is no interim
   posture.** A `<meta>` cannot carry `Content-Security-Policy-Report-Only`:
   both engines ignored the tag whole — nothing blocked and **zero violations
   reported**. So the choice is enforce or do not, there is no measure-first
   step, and a host that wants one needs an HTTP header it does not control on
   the `srcdoc` road at all.
4. **CSP inheritance is real and it NARROWS.** A policy on the embedding page
   intersects with the frame's: in S3 the frame was granted origin B and could
   not reach it. **And it took `WebAssembly.compile` down with it**
   (`script-src blocked wasm-eval`) because the *page's* policy did not carry
   `'wasm-unsafe-eval'` — so a page-level CSP added later would silently (a) cut
   every app's granted reach and (b) break the three v86 VM apps, and neither
   failure would point at the page. Anyone implementing §7 inherits this.

One engine difference, and the portable observation: a CSP-blocked `WebSocket`
**throws synchronously** in Firefox and fails **asynchronously** in Chrome,
where it is indistinguishable from a dead port. Both emit the `connect-src`
violation event — so the violation event is the observation to key on, not the
exception.

## Two rig bugs worth keeping, because both printed as a product verdict

- **`pages or {}`** — an empty dict is falsy, so the handler bound a *copy* and
  never saw the page each scenario writes. Every scenario reported *"the frame
  did not run"*, the control included.
- **`</script>` inside a JS string literal** ends the *enclosing* script element
  during HTML parsing. No error, no console message; the frame is simply never
  built. `js_string()` escapes it.

Both were caught by the control arm, which is the whole reason it is arm zero
and the verdict refuses to read anything above it until it holds.
