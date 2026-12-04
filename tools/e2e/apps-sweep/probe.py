#!/usr/bin/env python3
"""Do the REAL corpus apps actually run, in the shipped UI, in a real engine?

**Why this exists.** On 2026-11-01 the operator reported *"a lot of the apps
don't seem to work … the VM seems to work."* Nothing in `make test` can answer
that: the native suite never mounts a bundle, and `make e2e-worker` mounts the
**baked demo fixtures** (`--features demo-apps`: War, Calculator, Ping-L5, File
Probe), which are four hand-written files and not the 55-app corpus a deployment
actually carries. So the question *"is the app tier working?"* had no instrument
at all, and the answer had to be argued rather than measured.

This drives the launcher the way a person does — open the Apps window, click
card `i`, wait, then **look inside the frame** — and reports what the app
document contains, per app, with a verdict per app rather than a tally.

    # a served deployment carrying real apps + a grid
    make e2e-grid GRID_PORT=4481
    python3 tools/e2e/apps-sweep/probe.py http://localhost:8093/ --settle=5

    # one app, or a few, by name
    python3 tools/e2e/apps-sweep/probe.py http://localhost:8093/ --only=kolibri,chess

    # CAPABILITY mode: does each app's DECLARED capability actually work?
    python3 tools/e2e/apps-sweep/probe.py http://localhost:8093/ --caps \
        --only=weather,world-weather,world-radio,iptv,llm-chat,runner,code-editor,iade

To build a deployment with the real corpus (apps only, no content):

    make wasm DIST=dist-appcheck CORE_RUST_REF=<ref>
    make site OUT=dist-appcheck APPS_DIST=<entity-apps>/dist NO_SITES=1 \
         DEPLOY_CONFIG=1 DEMO_IDENTITY=1 SURFACE=chrome CORE_RUST_REF=<ref>
    make serve DIST=dist-appcheck PORT=8093

## What a verdict means, and the one thing it cannot see

`ok` is *the app's own document built a DOM* — `els > 8` and a non-empty body.
That is the difference between *"the app did not load"* and *"the app loaded",*
which is the operator's question and no more than that. It is **not** a claim
that the app WORKS: a chess board that renders and refuses moves scores `ok`,
and an app whose audio recorder was blocked by a page policy scores `ok` while
being broken in the way that matters (`B-52`). For capability-level questions
use `--caps` (below) or `tools/e2e/csp-probe`, which probes each kind directly.

## `--caps` — the app LOADED, but can it do the thing it declared?

Earned 2026-11-02: every one of the 55 apps scored `ok` above while **every
networked app was dead**, because *rendering a shell* and *reaching its data*
are different claims and this probe only made the first. ⇒ `--caps` asks the
second, **on the wire in both directions**, so each check goes green the day the
missing half is built rather than needing a human to re-read a screenshot:

- **`net`** — a live `fetch()` from inside the frame to an origin the app's own
  gated allowlist declares (`entity-apps` `test/run.js` `NETWORKED`, which is
  the authoritative per-origin list; see `PROBE_ORIGINS` below), plus the
  effective `connect-src` read off the injected policy. A `TypeError` in ~0 ms
  is a CSP denial, not a network failure — the timing is part of the verdict.
- **`fs`** — post the host an `x-fs-pick` and wait. **An unanswered request is
  the finding**, and it is the one the app itself reports as *"this launcher
  offers no My files"*. Silence here is a host gap, not an app bug.

⚠ **`--caps` makes network requests to third-party origins** (NOAA, NASA,
Open-Meteo). It is therefore not part of any `make` gate and never runs in CI:
a red could be someone else's outage. Run it deliberately, read the timing, and
treat a slow failure differently from an instant one.

⚠ **Read the card count first.** A run against a deployment whose catalog did
not resolve reports `0 cards` and then sweeps nothing — which prints as a clean
run with no failures. The summary line names the denominator for that reason.

⚠ **The frame is sandboxed with an opaque origin, and WebDriver can still enter
it.** Switching into the frame is how the inside gets read at all; a check
written from the outside can only see that an `<iframe>` exists, which is what
the desktop probe's app phase is limited to and why it could not answer this.

## Measured 2026-11-01, Firefox 149 headless, `feature/windowing-modes`

| deployment | apps | result |
|---|---|---|
| branch build + current corpus (`dist-appcheck`, 55 apps) | 55 | **55 rendered**, cold profile |
| …the same, after two reloads (a returning visitor) | 12 sampled | **12 rendered** |
| `local-sites/v27` release cut (its own Sep-22 client) | 36 | **36 rendered** |
| branch `dist/` (`demo-apps` fixtures only) | 4 | **4 rendered** |

⇒ The browser delivery was not the one failing. What that left was the desktop
delivery, where the WebView sends a page policy the browser does not — `B-52`.

## Measured 2026-11-02, Firefox 149 headless, `--caps`, the same 55-app corpus

| arm | real corpus (`:8093`) | a deployment where `reach` IS declared |
|---|---|---|
| `connect-src` grant, networked apps | **`(none)`** | the 18 declared origins |
| live `fetch` to the declared origin | **blocked, 0–1 ms** (4/4 apps) | **200 in 148 ms** |
| `x-fs-pick` answered | **no, 4 s timeout** (8/8 apps) | no — unchanged, nothing was built |

⇒ **Two findings, and they are not the same kind.** The network one is a missing
*declaration*: no manifest in the corpus carries `reach`, so our host denies
correctly and every networked app is dead (`B-55`, fixed upstream by one field).
The `x-fs` one is a missing *implementation*: four apps ask, this host answers
nothing (`B-56`). The second arm above is the falsification that the net check
can go green at all — without it, "blocked" would be unfalsifiable.
"""
import json
import sys
import time
import urllib.request

WEBDRIVER = "http://localhost:4481"
TIMEOUT = 120


def wd(method, url, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
        return json.loads(r.read() or b"{}")


# Everything the shell draws lives in a shadow root on `#dom-layer`.
CARDS = """
const host = document.getElementById('dom-layer');
if (!host || !host.shadowRoot) return null;
return [...host.shadowRoot.querySelectorAll('.app-card')]
  .map(c => (c.textContent||'').trim().split('\\n')[0].slice(0, 40));
"""

OPEN_WINDOW = """
const sr = document.getElementById('dom-layer').shadowRoot;
const want = arguments[0].toLowerCase();
const b = [...sr.querySelectorAll('.command-palette button')]
  .find(x => (x.textContent||'').toLowerCase().includes(want));
if (!b) return 'no palette entry for ' + want;
b.click();
return 'opened ' + b.textContent.trim();
"""

# BY INDEX, not by name. A text match picks whichever card happens to contain
# the string — "Radio" matches both `radio` and `world-radio` — so a sweep keyed
# to names can silently launch the same app twice and never touch another.
CLICK_CARD = """
const sr = document.getElementById('dom-layer').shadowRoot;
const c = [...sr.querySelectorAll('.app-card')][arguments[0]];
if (!c) return 'no card at index ' + arguments[0];
c.click();
return 'clicked';
"""

FRAME = """
const sr = document.getElementById('dom-layer').shadowRoot;
const f = sr.querySelector('iframe.gm-frame') || sr.querySelector('iframe');
if (!f) {
  const wc = sr.querySelector('.window-content');
  return {found: false, surface: (wc ? (wc.innerText||'') : '').slice(0, 200)};
}
const r = f.getBoundingClientRect();
const sd = f.getAttribute('srcdoc') || '';
const metas = [...sd.matchAll(/Content-Security-Policy" content="([^"]*)"/g)].map(m => m[1]);
return {found: true, w: Math.round(r.width), h: Math.round(r.height),
        delivery: f.hasAttribute('srcdoc') ? 'srcdoc' : 'src',
        srcdocLen: sd.length, src: f.getAttribute('src') || null,
        sandbox: f.getAttribute('sandbox'),
        // How many policies the frame carries: OURS, plus any the bundle ships
        // itself. Two is normal and they INTERSECT — see B-52.
        policies: metas.length,
        hasOurPolicy: metas.some(p => p.includes('wasm-unsafe-eval'))};
"""

FRAME_EL = """
const sr = document.getElementById('dom-layer').shadowRoot;
return sr.querySelector('iframe.gm-frame') || sr.querySelector('iframe');
"""

INNER = """
const d = document;
return {ready: d.readyState, title: d.title,
        els: d.querySelectorAll('*').length,
        bodyChildren: d.body ? d.body.children.length : -1,
        text: (d.body ? (d.body.innerText||'') : '').trim().slice(0, 160),
        canvases: [...d.querySelectorAll('canvas')].map(c => c.width + 'x' + c.height)};
"""

BACK = """
const sr = document.getElementById('dom-layer').shadowRoot;
const b = sr.querySelector('.gm-back');
if (!b) return 'no back bar';
b.click();
return 'back';
"""

ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"

# --- `--caps` -----------------------------------------------------------------

# One origin per networked app, taken from `entity-apps`' own `NETWORKED` table
# (`test/run.js`), which is the AUTHORITATIVE list: it is gated both ways — every
# origin in the bundle must be declared and every declaration must be reached —
# so it is neither a guess nor a scan of bundle bytes.
#
# ⚠ **Do not re-derive this by grepping bundles for `fetch(`.** Measured
# 2026-11-02, that scan reports **13** of 55 apps against `NETWORKED`'s **5**:
# the extra eight fetch a `blob:` of their own bytes, or carry a vendored
# library's dead remote path, or name a host in an attribution string. The
# cruder number is the same trap `app_reach`'s module doc records for `eval`
# (a hit inside a log string), one layer out.
PROBE_ORIGINS = {
    "weather": "https://api.weather.gov/points/38.9,-77.0",
    "world-weather": "https://api.open-meteo.com/v1/forecast"
                     "?latitude=52&longitude=13&current=temperature_2m",
    "world-radio": "https://gibs.earthdata.nasa.gov/wmts/epsg4326/best/1.0.0/WMTSCapabilities.xml",
    "iptv": "https://iptv-org.github.io/api/countries.json",
    "llm-chat": "https://huggingface.co/api/models?limit=1",
}

# ⛔ **An app's ID IS NOT RECOVERABLE FROM ITS CARD, and this table is the
# evidence.** The sweep sees only rendered card text, so `PROBE_ORIGINS` is
# matched against the card's NAME — and `llm-chat` ships as *"AI chat"*, which
# contains neither "llm" nor "chat-the-id". The first run of `--caps` therefore
# skipped it and printed a clean 8/8, because a key that matches nothing and a
# capability that works are the same output.
#
# ⇒ Any id whose name does not contain it needs a row here, and a NEW networked
# app with a renamed card is silently unprobed until someone adds one. The real
# repair is to read the catalog's `id` beside each card instead of its text;
# until the launcher exposes that, this is the honest version and it is listed
# in the summary so the gap is visible rather than inferred.
ALIASES = {"llm-chat": ["ai chat"]}

# Read the policy that actually governs this document, and say what it leaves
# open — on **both axes**.
#
# *Network:* `data:`/`blob:` are the app FLOOR and are not network, so a grant
# is what remains after they are removed — the difference between "deny" and
# "deny-looking".
#
# ⭐ *Code:* added 2026-11-03, when `eval`, `wasm` and `worker` stopped being
# ambient and became per-release declarations (`PROPOSAL-APP-CONVENTION-APPLICATION`
# DRAFT 3 §5.1, R5). Before that the three were in every policy and reading
# them told you nothing; now **this is the only instrument that can say whether
# the app running in front of a person got the capability it needs**, and 14 of
# the 52 corpus apps need one. A worker app whose `worker-src` reads `'none'`
# renders a perfectly good shell and then does nothing — `els` cannot see it.
GRANT = """
const out = {};
for (const m of document.querySelectorAll('meta[http-equiv="Content-Security-Policy"]')) {
  for (const d of (m.getAttribute('content') || '').split(';')) {
    const t = d.trim().split(/\\s+/).filter(Boolean);
    if (!t.length) continue;
    const kind = t[0];
    if (['connect-src', 'img-src', 'media-src'].includes(kind)) {
      const net = t.slice(1).filter(s => s !== 'data:' && s !== 'blob:');
      // Several policies intersect (ours + any the bundle ships). Report each.
      (out[kind] = out[kind] || []).push(net.length ? net : ["(none)"]);
    } else if (kind === 'script-src' || kind === 'worker-src') {
      (out[kind] = out[kind] || []).push(t.slice(1));
    }
  }
}
return out;
"""

# ⛔⛔ **A WEBDRIVER-INJECTED SCRIPT IS NOT GOVERNED BY THE DOCUMENT'S CSP, so a
# driver-run capability probe measures the DRIVER** (measured 2026-11-03, and
# the first cut of this arm shipped the wrong answer for two apps before the
# contradiction gave it away).
#
# The evidence, which is why this is stated rather than assumed: `calculator`
# ships its own lockdown policy whose `script-src` is a list of `sha256-…`
# hashes with **no `'unsafe-eval'` and no `'wasm-unsafe-eval'`** — and a driver
# `executeAsyncScript` calling `(0, eval)` and `WebAssembly.compile` inside it
# reported **both working**. A capability that the document's policy cannot
# permit cannot be working in the document.
#
# ⇒ **`eval` and `wasm` are read off the EFFECTIVE POLICY, not run.** The
# `tools/e2e/csp-probe` arms that *do* run them are sound for the opposite
# reason: there the probe source is injected **into the bundle**, so it is page
# script under the page's policy.
#
# **`worker` is still run, and it is sound**: creating a `Worker` from a `blob:`
# URL is a *document fetch* checked against `worker-src` whoever started it, so
# the driver cannot smuggle it in. It is kept as the one live cross-check — and
# it is the capability most likely to be silently revoked by an intersection.
CODE_WORKER = """
const done = arguments[arguments.length - 1];
try {
  const w = new Worker(URL.createObjectURL(new Blob(['self.postMessage(1)'],
    {type: 'text/javascript'})));
  w.onmessage = () => { done(true); w.terminate(); };
  w.onerror = () => done(false);
  setTimeout(() => done(false), 1500);
} catch (e) { done(false); }
"""


def effective(grant, directive, fallback="default-src"):
    """Every policy's value for `directive`, following one fallback hop.

    **CSP composes by INTERSECTION**: a document under two policies may do only
    what both allow. In this corpus that is not hypothetical — **9 of the 52
    apps ship their own lockdown `<meta>`** (`calculator`, `code-editor`,
    `diagram`, `doc-converter`, `pdf-tools`, `photo-editor`, `slides`,
    `spreadsheets`, `wordsmith`), with `connect-src 'none'` and
    `worker-src 'none'` of their own. So "the host granted it" is not the
    question a person cares about; "is it available" is.
    """
    vals = grant.get(directive) or []
    if not vals:
        vals = grant.get(fallback) or []
    return vals


def code_posture(grant):
    """What the frame's policies, intersected, actually permit — per §5.1 word."""
    scripts = effective(grant, "script-src")
    workers = effective(grant, "worker-src") or effective(grant, "script-src")
    allows = lambda vals, tok: bool(vals) and all(tok in v for v in vals)
    return {
        "eval": allows(scripts, "'unsafe-eval'"),
        "wasm": allows(scripts, "'wasm-unsafe-eval'"),
        "worker": allows(workers, "blob:"),
    }


# Ask the HOST for a folder, the way `sdk/hostext.js` `fs` does, and wait.
# **Silence is the measurement.** A host that implements `x-fs` answers either
# `x-fs-picked` or a closed refusal (`CONTRACT.md` §3: "refusal is an outcome,
# never silence"), so `answered: false` separates "no host support" from "the
# person cancelled". The reply shape is NOT asserted here — that is the job of
# whatever gate lands with the implementation.
FS_PICK = """
const done = arguments[arguments.length - 1];
const t0 = Date.now();
let settled = false;
const finish = v => { if (!settled) { settled = true; done(v); } };
const onMsg = e => {
  const d = e.data;
  if (!d || d.source !== 'entity-host') return;
  if (typeof d.type === 'string' && d.type.indexOf('x-fs') === 0) {
    finish({answered: true, type: d.type, ok: d.ok, reason: d.reason || null,
            ms: Date.now() - t0});
  }
};
window.addEventListener('message', onMsg);
window.parent.postMessage(
  {source: 'entity-app', type: 'x-fs-pick', id: 'probe-1', kind: 'folder',
   mode: 'read', why: 'apps-sweep --caps'}, '*');
setTimeout(() => finish({answered: false, ms: Date.now() - t0}), 4000);
"""


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = lambda name, dflt: next(
        (a.split("=", 1)[1] for a in argv if a.startswith(f"--{name}=")), dflt)
    settle = float(opt("settle", "5"))
    window = opt("window", "apps")
    only = [s.strip().lower() for s in opt("only", "").split(",") if s.strip()]
    base = opt("webdriver", WEBDRIVER).rstrip("/")
    reloads = int(opt("reloads", "0"))
    caps_mode = "--caps" in argv

    caps = {"capabilities": {"alwaysMatch": {
        "browserName": "firefox",
        "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]},
    }}}
    sid = wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return wd("POST", f"{base}/session/{sid}/execute/sync",
                  {"script": src, "args": args or []})["value"]

    def js_async(src, args=None):
        return wd("POST", f"{base}/session/{sid}/execute/async",
                  {"script": src, "args": args or []})["value"]

    # `--caps` runs two async scripts per app; the default 0 ms script timeout
    # rejects every one of them.
    wd("POST", f"{base}/session/{sid}/timeouts", {"script": 30000})

    results = []
    try:
        wd("POST", f"{base}/session/{sid}/url", {"url": url})
        # Wait for the shell rather than sleeping a guess: the palette is the
        # first thing that exists only after boot.
        for _ in range(40):
            time.sleep(0.5)
            if js("const h=document.getElementById('dom-layer');"
                  "return !!(h && h.shadowRoot && h.shadowRoot.querySelector('.command-palette'))"):
                break
        else:
            print("!! the shell never drew a command palette — nothing to sweep")
            return 1

        # A returning visitor, when asked for: the catalog and the window roster
        # both come back off the durable tree on this path, not off the publish.
        for i in range(reloads):
            wd("POST", f"{base}/session/{sid}/refresh", {})
            time.sleep(12)
            print(f"reloaded ({i + 1}/{reloads})")

        print(js(OPEN_WINDOW, [window]))
        time.sleep(4)
        names = js(CARDS) or []
        print(f"{len(names)} launcher cards in the {window!r} window")

        for i, name in enumerate(names):
            if only and not any(o in name.lower() for o in only):
                continue
            js(CLICK_CARD, [i])
            time.sleep(settle)
            fr = js(FRAME)
            inner = None
            if isinstance(fr, dict) and fr.get("found"):
                el = js(FRAME_EL)
                try:
                    ref = list(el.values())[0] if isinstance(el, dict) else None
                    wd("POST", f"{base}/session/{sid}/frame", {"id": {ELEMENT_KEY: ref}})
                    inner = js(INNER)
                    if caps_mode:
                        caps = {"grant": js(GRANT)}
                        # Keyed on the app ID, matched against the card's text.
                        # `world-radio` and `radio` both contain "radio", so the
                        # LONGEST matching id wins — the same aliasing trap the
                        # card loop above is indexed to avoid.
                        hit = sorted((k for k in PROBE_ORIGINS
                                      if any(a in name.lower() for a in
                                             [k.replace("-", " ")] + ALIASES.get(k, []))),
                                     key=len, reverse=True)
                        if hit:
                            caps["origin"] = PROBE_ORIGINS[hit[0]]
                            caps["net"] = js_async(FETCH, [caps["origin"]])
                        caps["worker_ran"] = js_async(CODE_WORKER)
                        caps["fs"] = js_async(FS_PICK)
                        inner["caps"] = caps
                    wd("POST", f"{base}/session/{sid}/frame/parent", {})
                except Exception as e:  # a frame that died takes the switch with it
                    inner = {"err": f"{type(e).__name__}: {e}"}
            d = inner if isinstance(inner, dict) else {}
            ok = d.get("els", 0) > 8 and d.get("bodyChildren", 0) > 0
            results.append({"i": i, "app": name, "frame": fr, "inner": inner, "ok": bool(ok)})
            print(f"  [{i:2}] {'ok  ' if ok else '⛔  '} {name[:30]:32} "
                  f"els={d.get('els')} canvases={len(d.get('canvases') or [])} "
                  f"text={json.dumps(d.get('text', ''))[:52]}")
            if caps_mode and isinstance(d.get("caps"), dict):
                c = d["caps"]
                cs = c.get("grant", {}).get("connect-src")
                net, fs = c.get("net"), c.get("fs") or {}
                if net is not None:
                    v = (f"REACHED {net.get('status')} in {net.get('ms')} ms"
                         if net.get("ok") else
                         f"BLOCKED after {net.get('ms')} ms — {net.get('err')}")
                    print(f"         net: {v}\n"
                          f"              connect-src grant={json.dumps(cs)[:90]}")
                g = c.get("grant", {})
                post = code_posture(g)
                n_pol = len(g.get("script-src") or [])
                ran = c.get("worker_ran")
                print(
                    "         code: "
                    + " ".join(f"{k}={'yes' if post.get(k) else 'NO '}" for k in post)
                    + f"   [{n_pol} policy(ies) intersecting]"
                    + f"   worker RAN={ran}"
                    + ("  ⚠ a worker ran that the policy does not permit"
                       if ran and not post["worker"] else
                       "  ⚠ the policy permits a worker and none ran"
                       if post["worker"] and ran is False else "")
                )
                print(f"         fs : " + ("answered " + str(fs.get("type"))
                                           if fs.get("answered")
                                           else f"NO ANSWER in {fs.get('ms')} ms"
                                                " — this host offers no x-fs"))
                # ⭐ Is the HOST's own policy pinned (amendment 1), in the
                # deployment a person is looking at? Added 2026-11-03 with the
                # pinned floor: "the app rendered" proves the hashes matched,
                # and this line says whether there were any — the difference
                # between a floor that pins and one that fell back to unpinned
                # inline without anybody noticing. The host's policy is the one
                # carrying `data: blob:` in `img-src`; a bundle's own lockdown
                # is reported beside it as a second row.
                for k, srcs in enumerate(g.get("script-src") or []):
                    pinned = [t for t in srcs if t.startswith("'sha256-")]
                    unpinned = [t for t in srcs if t in ("'unsafe-inline'", "blob:")]
                    print(f"         scr: policy#{k} {len(pinned)} hash(es)"
                          + (f", unpinned {unpinned}" if unpinned else ", nothing unpinned")
                          + (" ⚠ NO hashes and nothing unpinned — this document's own"
                             " scripts cannot run" if not pinned and not unpinned else ""))
            js(BACK)
            time.sleep(1.5)
    finally:
        try:
            wd("DELETE", f"{base}/session/{sid}")
        except Exception:
            pass

    bad = [r["app"] for r in results if not r["ok"]]
    print(f"\n=== {len(results) - len(bad)} / {len(results)} rendered"
          + (f"; FAILED: {bad}" if bad else ""))

    # ⚠ A render tally beside a dead capability is the reassuring half of a true
    # sentence, which is how this mode came to exist: on 2026-11-02 every one of
    # 55 apps rendered while every networked app was blocked. So `--caps` always
    # prints its own denominators, and never lets the line above stand alone.
    if caps_mode:
        caps = [(r["app"], r["inner"]["caps"]) for r in results
                if isinstance(r.get("inner"), dict)
                and isinstance(r["inner"].get("caps"), dict)]
        netted = [(a, c["net"]) for a, c in caps if c.get("net") is not None]
        reached = [a for a, n in netted if n.get("ok")]
        answered = [a for a, c in caps if (c.get("fs") or {}).get("answered")]
        # The code axis, per §5.1 word, read off the effective policy — and
        # the live worker arm beside it, because a disagreement between the two
        # is a finding either way.
        posts = [(a, code_posture(c.get("grant", {}))) for a, c in caps]
        for word in ("eval", "wasm", "worker"):
            got = [a.split("  ")[0][:22] for a, pp in posts if pp.get(word)]
            print(f"=== caps: the effective policy permits {word} in "
                  f"{len(got)} / {len(posts)} probed app(s)"
                  + (f" — {got}" if got and len(got) <= 16 else ""))
        ran = [a for a, c in caps if c.get("worker_ran")]
        print(f"=== caps: a blob worker actually RAN in {len(ran)} / {len(caps)} "
              "(the one live arm a driver cannot smuggle past CSP)")
        print(f"=== caps: net {len(reached)} / {len(netted)} reached their declared "
              f"origin; x-fs answered for {len(answered)} / {len(caps)} apps asked")
        # Name what was NOT probed. A networked app the name match missed looks
        # exactly like a networked app that works (the `llm-chat` / "AI chat"
        # case above), and that is the one failure this summary must not make.
        unprobed = sorted(set(PROBE_ORIGINS) - {
            k for k in PROBE_ORIGINS
            for a, _ in netted
            if any(x in a.lower() for x in [k.replace("-", " ")] + ALIASES.get(k, []))})
        if unprobed:
            print(f"      ⚠ NOT net-probed this run: {unprobed} — either filtered out by"
                  " --only, absent from this deployment, or the card name stopped"
                  " matching the id (see ALIASES)")
        for a, n in netted:
            if not n.get("ok"):
                print(f"      net blocked: {a[:34]}  ({n.get('ms')} ms"
                      + (" — instant, so a policy denial" if (n.get("ms") or 0) < 50
                         else " — slow, so possibly the far end") + ")")
        if len(answered) < len(caps):
            print(f"      x-fs unanswered: {len(caps) - len(answered)} app(s) — a host gap,"
                  " not an app bug (CONTRACT.md §3: refusal is never silence)")
    if not results:
        print("   (nothing was swept — see the card count above, which is the denominator)")
        return 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
