# `csp-probe` — is the app frame's network policy actually enforced?

```bash
make e2e-grid GRID_PORT=4455                       # a correct node, not an old one
make csp-probe WEBDRIVER=http://localhost:4455     # firefox
make csp-probe WEBDRIVER=http://localhost:4465 CSP_BROWSER=chrome
```

`make test` gates the **derivation** (`src/app_reach.rs`). Only an engine can say
whether it honours a `<meta http-equiv>` policy inside a **sandboxed,
opaque-origin `srcdoc`** frame — the delivery every third-party app takes. This
asks it, over three origins the probe serves itself, and reads the engine's own
`securitypolicyviolation` events so a denial is never *inferred* from a failure
that could have had another cause.

Exit **0** every check passed · **1** a check failed · **2 INCONCLUSIVE** — the
control arm did not hold, so the run measured the rig.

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
