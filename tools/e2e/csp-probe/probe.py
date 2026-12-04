#!/usr/bin/env python3
"""Is the per-frame network policy actually ENFORCED? Measured in a real engine.

`src/app_reach.rs` derives a content-security policy and injects it into the app
frame, and `make test` gates the derivation. **A derivation is not an
enforcement.** Whether an engine honours a `<meta http-equiv>` policy inside a
*sandboxed, opaque-origin `srcdoc`* frame — the one delivery every third-party
app takes — is a fact about Firefox and Chrome that no native test can reach.
This probe asks them.

It is deliberately NOT a phase of `tests/e2e_worker.rs`: it needs three origins
and a page-level policy of its own, it does not boot the app, and the 32k-line
harness is the wrong place for a question about the platform rather than about
us.

    make csp-probe                 # the whole thing, in the image
    python3 tools/e2e/csp-probe/probe.py --webdriver http://localhost:4444

Needs a Selenium node — `make e2e-grid` stands up a correct one.

## The scenarios, and why S4 and S6 are the ones to read first

| # | frame policy | page policy | what it establishes |
|---|---|---|---|
| S1 | the **pinned** floor (`Reach::DENY`, no capability, the frame's own scripts by hash) | none | the default denies all three kinds, **the payload's own script still runs**, and nothing can assemble code |
| S2 | `connect` granted to origin B | none | a grant in one kind is that kind only (the draft's APP-5 / APP-6) |
| S3 | `connect` granted to origin B | `connect-src 'none'` | **inheritance** — does the embedder's policy narrow the frame's? |
| S4 | **none** | none | **the control** |
| S5 | the pinned floor, report-only | none | is a measure-first posture available via `<meta>` at all? |
| S6 | the **widest** policy we emit (unpinned + every capability) | **the desktop shell's own, read from `src-tauri/tauri.conf.json`** | ⭐ does the delivery we ship on the desktop revoke what we grant? |
| S7 | `connect` granted to origin B | the desktop shell's own | does a GRANT still reach its origin there? |
| S8 | derived with **`Requires::eval`** granted (the unpinned shape) | none | ⭐ the CODE axis: is `eval` a real grant, and is it *only* that? |
| S9 | the **legacy-catalog cutover** — pinned + `blob:` + `wasm` + `worker` | none | ⭐⭐ **the posture the live 52-app corpus runs under** |
| S10 | the **old unpinned floor** (`'unsafe-inline' blob:`, nothing declared) | none | ⛔ **amendment 1's defect, measured**: `eval` refused by name, an assembled script admitted |

## ⭐ The script axis, since `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 amendment 1

`eval` is **any** script source that runs code the release does not contain —
`'unsafe-eval'`, unpinned `'unsafe-inline'`, or a `blob:`/`data:` script source
— and *"the conformant floor admits the release's own scripts by hash"*. So
every scenario's policy carries **the hashes of the frame document's own
script**, computed by `script_hashes()` from the exact text the frame will
carry. Three consequences for anyone reading a run:

- `inline-script ran` is no longer a formality. It is the arm that says a real
  engine accepts the digests this host computes (`src/script_pin.rs`, validated
  against `entity-apps`' own `build.py` lockdown over 225 hashes).
- **If the `script-src` splice is ever missed, every arm in that scenario reads
  `missing`** — the pinned file carries `script-src 'none'`, deliberately, so a
  forgotten substitution runs nothing instead of everything.
- `worklet-blob` **inverted**: a `blob:` module is `eval`, so the floor refuses
  it and the dated legacy cutover (S9) is what keeps the 27 recording bundles
  working until a catalog entry can declare. `A-111` is the open question
  underneath it — `addModule` takes a URL and an opaque origin has no `'self'`.

**The code axis is read as a PAIR of arms per capability**, S1 against S8/S9: the
same probe must be *blocked* under a release that declared nothing and *allowed*
under one that declared it. One arm alone proves nothing — a grant that reads as
one and denies in fact is this module's oldest failure mode, and so is a denial
that was never enforced.

**Two of the probes are read as QUESTIONS keyed on the violation event, not as
checks:** a run-time `@font-face` with a `data:` src (`pdf-tools`' shape, which
`AE-2` widened the floor for) and a **nested** sandboxed `srcdoc` frame
(`iade`'s shape, which `frame-src 'none'` may refuse — `B-67`). For both, a
load failure has two possible causes and only the engine's own
`securitypolicyviolation` report tells them apart.

**S6 exists because S3's answer was acted on in only one of our two
deliveries.** S3 established that inheritance happens; the note recording it
said our page emits no policy, which was a grep of `index.html` — and the
desktop WebView had been sending one from `tauri.conf.json` all along. Six floor
capabilities were measurably revoked there, in the desktop app only, with
nothing in any app pointing at the shell. A scenario that reads the shipped
string is how that stays fixed.

**S4 is the falsifier.** If an unpoliced frame also fails to reach origin C then
the rig is measuring its own plumbing — a blocked port, a missing CORS header, a
typo in a URL — and every "blocked" above it is worthless. This repo has already
paid for that lesson once, in a grant probe whose every arm came back 400 for a
reason that was ours: *when a probe refuses, put something you already know is
accepted through the same call before you believe the refusal is about your
subject.*

## Why the fixtures send CORS headers

A cross-origin `fetch` fails without `Access-Control-Allow-Origin` whether or not
a policy exists, so a rig that serves plain files cannot tell a CSP denial from a
CORS denial. Both fixture origins answer `*`. And the frame is sandboxed without
`allow-same-origin`, so its origin is **opaque** and it sends `Origin: null` —
which `*` covers and a reflected allowlist would not.

## How a result gets out of an opaque-origin frame

`parent.postMessage(…, "*")`. A sandboxed frame has no readable origin and
cannot be read by the page, but it can still post. Each probe reports its own
outcome, and the frame also forwards every `securitypolicyviolation` event —
**that is the direct evidence**: a violation event names the directive that did
the blocking, so "blocked" is never inferred from a failure that could have had
another cause.
"""

import argparse
import base64
import hashlib
import http.server
import json
import os
import socketserver
import sys
import threading
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))

# The policy the product derives for an app that declared nothing, pinned so the
# rig and the product cannot drift apart silently. The native gate
# `the_probes_pinned_policy_is_the_one_the_product_derives` reads this same file
# through `include_str!`, so a change to `csp_for` that forgets this file fails
# `make test` rather than producing a probe that measures a policy nobody ships.
POLICY_DENY = open(os.path.join(HERE, "policy-deny.txt"), encoding="utf-8").read().strip()

# A 1×1 transparent PNG — a real image, so `onload` means the bytes arrived and
# were decoded rather than that an error handler did not fire.
PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000a49444154789c6300010000050001" "0d0a2db4" "0000000049454e44ae426082"
)

# ---------------------------------------------------------------------------
# The fixture origins
# ---------------------------------------------------------------------------


class Handler(http.server.BaseHTTPRequestHandler):
    """Three files and the CORS headers that make a denial mean something."""

    pages = {}

    def log_message(self, *a):  # quiet
        pass

    def _send(self, body, ctype):
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path in self.pages:
            body, ctype = self.pages[path]
            return self._send(body, ctype)
        if path == "/ok.json":
            return self._send(b'{"ok":true}', "application/json")
        if path == "/pixel.png":
            return self._send(PNG, "image/png")
        if path == "/child.html":
            # A nested frame's child that REPORTS ITSELF, for the frame-src
            # control arm. ⚠ `onload` is not evidence a frame loaded: when CSP
            # refuses a frame the engine puts `about:blank` in it and `onload`
            # fires for THAT — measured here, where the first cut of the arm
            # read 'allowed' for a frame the policy had blocked. A document
            # that posts can only post if it ran.
            return self._send(
                b"<!doctype html><script>top.postMessage(JSON.stringify("
                b'{"kind":"probe","data":{"probe":"nested-url","result":"allowed",'
                b'"detail":"a URL child RAN"}}), \'*\');</script>',
                "text/html",
            )
        if path == "/tone.wav":
            # 44-byte WAV header + one sample of silence: enough for `canplay`.
            body = (
                b"RIFF" + (36 + 2).to_bytes(4, "little") + b"WAVEfmt "
                + (16).to_bytes(4, "little") + (1).to_bytes(2, "little")
                + (1).to_bytes(2, "little") + (8000).to_bytes(4, "little")
                + (16000).to_bytes(4, "little") + (2).to_bytes(2, "little")
                + (16).to_bytes(2, "little") + b"data" + (2).to_bytes(4, "little")
                + b"\x00\x00"
            )
            return self._send(body, "audio/wav")
        self.send_error(404)

    def do_HEAD(self):
        self.do_GET()


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


def serve(port, pages=None):
    # `pages or {}` would be a BUG here and was one: an empty dict is falsy, so
    # the handler bound a *copy* and never saw the page each scenario writes
    # into the caller's dict. It presented as "the frame did not run" in all
    # four scenarios — the control included, which is how it was caught.
    h = type("H", (Handler,), {"pages": {} if pages is None else pages})
    s = Server(("0.0.0.0", port), h)
    threading.Thread(target=s.serve_forever, daemon=True).start()
    return s


# ---------------------------------------------------------------------------
# The page and the framed probes
# ---------------------------------------------------------------------------

FRAME_PROBES = """
<script>
  var out = [];
  function say(name, result, detail) {
    out.push({probe: name, result: result, detail: detail || ''});
    parent.postMessage(JSON.stringify({kind: 'probe', data: out[out.length - 1]}), '*');
  }
  // THE DIRECT EVIDENCE: the engine naming the directive that blocked.
  document.addEventListener('securitypolicyviolation', function (e) {
    parent.postMessage(JSON.stringify({kind: 'violation', data: {
      directive: e.violatedDirective || e.effectiveDirective || '?',
      blocked: String(e.blockedURI || '').slice(0, 120)
    }}), '*');
  });

  // The floor: the app runs at all. If this never arrives, `script-src` broke
  // the payload format and nothing else in the run means anything.
  say('inline-script', 'ran');

  function url(origin, p) { return origin + p; }
  var B = '__B__', C = '__C__';

  function probeFetch(name, origin) {
    try {
      fetch(url(origin, '/ok.json'), {cache: 'no-store'})
        .then(function (r) { return r.json(); })
        .then(function (j) { say(name, j && j.ok ? 'allowed' : 'odd'); })
        .catch(function (e) { say(name, 'blocked', String(e).slice(0, 80)); });
    } catch (e) { say(name, 'blocked', 'threw: ' + String(e).slice(0, 80)); }
  }
  probeFetch('fetch-B', B);
  probeFetch('fetch-C', C);

  function probeImg(name, src) {
    var i = new Image();
    i.onload = function () { say(name, 'allowed'); };
    i.onerror = function () { say(name, 'blocked'); };
    i.src = src;
  }
  probeImg('img-B', url(B, '/pixel.png'));

  // The floor again: 35 of 38 shipped bundles build their own bytes.
  try {
    var blob = new Blob([new Uint8Array(__PNGBYTES__)], {type: 'image/png'});
    probeImg('img-blob', URL.createObjectURL(blob));
  } catch (e) { say('img-blob', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  var a = new Audio();
  a.oncanplay = function () { say('media-B', 'allowed'); };
  a.onerror = function () { say('media-B', 'blocked'); };
  a.src = url(B, '/tone.wav');
  a.load();

  // `connect-src` governs sockets too. A sync throw and an async error are
  // different observations and both are recorded rather than merged.
  try {
    var ws = new WebSocket(C.replace('http://', 'ws://') + '/sock');
    ws.onopen = function () { say('ws-C', 'allowed'); ws.close(); };
    ws.onerror = function () { say('ws-C', 'error-async'); };
    setTimeout(function () { say('ws-C-timeout', 'no-verdict'); }, 2500);
  } catch (e) { say('ws-C', 'blocked', 'threw: ' + String(e).slice(0, 80)); }

  // The two grants the floor hands every app because no field can declare them.
  try {
    // (module (func))  — the smallest valid wasm binary.
    var wasm = new Uint8Array([0,97,115,109,1,0,0,0]);
    WebAssembly.compile(wasm)
      .then(function () { say('wasm-compile', 'allowed'); })
      .catch(function (e) { say('wasm-compile', 'blocked', String(e).slice(0, 80)); });
  } catch (e) { say('wasm-compile', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  try {
    var w = new Worker(URL.createObjectURL(new Blob(
      ['self.postMessage(1)'], {type: 'text/javascript'})));
    w.onmessage = function () { say('worker-blob', 'allowed'); w.terminate(); };
    w.onerror = function (e) { say('worker-blob', 'blocked', String(e.message || '').slice(0, 60)); };
  } catch (e) { say('worker-blob', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // An AudioWorklet module from a blob: URL — **the audio corpus's real
  // shape**, not a synthetic one. Every app that records goes through the SDK's
  // recorder worklet, which is built at runtime as a blob, and the directive
  // that governs it is `script-src` rather than `worker-src`. It was the first
  // thing lost when a page policy without `blob:` was in front of it, in five
  // bundles measured, so it is probed on its own.
  try {
    var ac = new (window.AudioContext || window.webkitAudioContext)();
    var mod = URL.createObjectURL(new Blob(
      ["registerProcessor('p', class extends AudioWorkletProcessor { process(){return true;} })"],
      {type: 'text/javascript'}));
    ac.audioWorklet.addModule(mod)
      .then(function () { say('worklet-blob', 'allowed'); })
      .catch(function (e) { say('worklet-blob', 'blocked', String(e).slice(0, 70)); });
  } catch (e) { say('worklet-blob', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // A `fetch` of our OWN bytes. `connect-src` is a network directive and this
  // is not a network request, which is exactly why losing it is invisible: the
  // app is reading something it just built.
  try {
    var fu = URL.createObjectURL(new Blob(['ok'], {type: 'text/plain'}));
    fetch(fu).then(function (r) { return r.text(); })
      .then(function (t) { say('fetch-blob', t === 'ok' ? 'allowed' : 'odd'); })
      .catch(function (e) { say('fetch-blob', 'blocked', String(e).slice(0, 70)); });
  } catch (e) { say('fetch-blob', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ⭐⭐ **A script element the payload BUILDS FROM A STRING** — the construct
  // `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 **amendment 1** rules is
  // `eval`: *"code the release ships is format; code a payload assembles is
  // eval"*. Under an unpinned `'unsafe-inline'` policy it runs, and
  // `'unsafe-eval'` is not needed for it — which is exactly why the floor we
  // shipped until 2026-11-03 PROVIDED eval while refusing the token by name.
  // Read as a pair against `eval-string`: under the old floor (S10) one is
  // refused and the other is admitted, and they are the same capability.
  try {
    var inj = document.createElement('script');
    inj.textContent = "window.__INJECTED__ = 1;";
    document.head.appendChild(inj);
    say('inline-injected', window.__INJECTED__ === 1 ? 'allowed' : 'blocked',
        window.__INJECTED__ === 1 ? '' : 'the element was appended and did not run');
  } catch (e) { say('inline-injected', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // The same capability by the other route the amendment names: a script
  // element whose `src` is a blob of the payload's own bytes. `script-src
  // blob:` governs it, which is the source the 27 recording bundles need for
  // their worklet — so this arm is what says whether pinning the floor and
  // keeping `blob:` are separable at all.
  try {
    var bs = document.createElement('script');
    bs.src = URL.createObjectURL(new Blob(['window.__BLOBSCRIPT__ = 1;'],
      {type: 'text/javascript'}));
    bs.onload = function () {
      say('script-blob', window.__BLOBSCRIPT__ === 1 ? 'allowed' : 'odd');
    };
    bs.onerror = function () { say('script-blob', 'blocked'); };
    document.head.appendChild(bs);
    setTimeout(function () {
      if (window.__BLOBSCRIPT__ !== 1) say('script-blob-timeout', 'no-verdict');
    }, 2000);
  } catch (e) { say('script-blob', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ── the CODE axis (`x-eval` → Requires::eval), both arms ──
  // **The app's own spelling**, not a synthetic one: `iade` and `runner` both
  // evaluate the person's typed line as `(0, eval)(String(code))` — indirect
  // eval. Under the floor this must be BLOCKED (the denial is real) and under
  // the eval grant it must be ALLOWED (the grant is real). A grant that reads
  // as one and denies in fact is the failure mode this whole module is about.
  try {
    var ev = (0, eval)('1 + 1');
    say('eval-string', ev === 2 ? 'allowed' : 'odd');
  } catch (e) { say('eval-string', 'blocked', String(e.name || e).slice(0, 60)); }

  // A `@font-face` whose `src` is a `data:` URL, built at run time and handed
  // to `insertRule` — **`pdf-tools`' real shape** (vendored pdf.js does exactly
  // this for a PDF's embedded fonts, 1/52 bundles). `font-src 'none'` denied
  // it until 2026-11-03; `AE-2` widened the floor to the local schemes, and
  // this is the arm that says whether the widening was needed and whether it
  // works. ⚠ `document.fonts.load` resolves either way in some engines, so the
  // verdict is the VIOLATION EVENT, not the promise — a `font-src` violation
  // arriving is the direct evidence, and its absence is the grant holding.
  try {
    var st = document.createElement('style');
    document.head.appendChild(st);
    // A minimal valid WOFF is not needed: the directive is checked when the
    // rule's src is FETCHED, which is what we are measuring.
    st.sheet.insertRule("@font-face{font-family:probe;src:url(data:font/woff;base64,d09GRgABAAAAAAAQAAA=)}", 0);
    var probeEl = document.createElement('span');
    probeEl.style.font = '12px probe';
    probeEl.textContent = 'x';
    document.body.appendChild(probeEl);
    document.fonts.load('12px probe').then(function () {
      say('font-data', 'allowed');
    }).catch(function (e) { say('font-data', 'blocked', String(e).slice(0, 60)); });
  } catch (e) { say('font-data', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ⭐ A NESTED sandboxed `srcdoc` frame — **`iade`'s real shape**, and the one
  // thing in the corpus the floor's `frame-src 'none'` might refuse (`B-67`).
  // IADE builds `createElement('iframe')` + `sandbox="allow-scripts"` +
  // `srcdoc` to run the app being edited. Whether `frame-src` governs an
  // `about:srcdoc` child at all is a fact about the engines, not about us, and
  // guessing it decides whether landing `x-eval` actually makes IADE run.
  // The child posts to `top`, because `parent` is this frame.
  try {
    var nf = document.createElement('iframe');
    nf.setAttribute('sandbox', 'allow-scripts');
    nf.onload = function () { say('nested-srcdoc-onload', 'fired'); };
    document.body.appendChild(nf);
    nf.srcdoc = '<!doctype html><script>top.postMessage(JSON.stringify('
      + '{kind:"probe",data:{probe:"nested-srcdoc",result:"allowed",detail:"the child ran"}}'
      + '), "*");<\\/script>';
    setTimeout(function () { say('nested-srcdoc-timeout', 'no-verdict'); }, 2000);
  } catch (e) { say('nested-srcdoc', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ⭐⭐ **The control arm for the one above, and without it that probe proves
  // nothing.** "No `frame-src` violation arrived" has two causes: the directive
  // does not govern an `about:srcdoc` child, or this rig cannot observe a frame
  // block at all. So load a nested frame from a real URL under the same
  // `frame-src 'none'`: if THAT is blocked and reports the directive, the rig
  // can see frame blocks, and the srcdoc result above is about the local scheme
  // rather than about our instruments. Same rule as S4 for the whole run —
  // *when a probe refuses, put something you already know is refused through
  // the same call.*
  // ⚠ The verdict is the CHILD POSTING, never `onload`: a frame the policy
  // refuses gets `about:blank` and fires `onload` anyway. The first cut of this
  // arm read 'allowed' off that, which would have made the srcdoc answer above
  // look proven by an arm that proved nothing.
  try {
    var uf = document.createElement('iframe');
    uf.setAttribute('sandbox', 'allow-scripts');
    uf.onload = function () { say('nested-url-onload', 'fired (NOT evidence)'); };
    document.body.appendChild(uf);
    uf.src = url(C, '/child.html');
    setTimeout(function () { say('nested-url-timeout', 'no-verdict'); }, 2000);
  } catch (e) { say('nested-url', 'blocked', 'threw: ' + String(e).slice(0, 60)); }
</script>
"""

PAGE = """<!doctype html>
<html><head><meta charset="utf-8">__PAGE_POLICY__<title>csp probe</title></head>
<body>
<script>
  window.__R__ = {probes: [], violations: []};
  addEventListener('message', function (e) {
    var m; try { m = JSON.parse(e.data); } catch (x) { return; }
    if (m.kind === 'probe') window.__R__.probes.push(m.data);
    if (m.kind === 'violation') window.__R__.violations.push(m.data);
  });
</script>
<iframe id="f" sandbox="__SANDBOX__" allow="screen-wake-lock *"></iframe>
<script>
  // The bundle a publisher shipped: the two head shapes the corpus has, and the
  // policy injected exactly where `app_reach::with_policy` puts it — after the
  // charset declaration, before the first script.
  var bundle = '<!doctype html>\\n<html lang="en">\\n<head>\\n<meta charset="utf-8">\\n'
    + __FRAME_POLICY__ + '<title>app</title>\\n</head>\\n<body>' + __PROBES__ + '</body></html>';
  document.getElementById('f').setAttribute('srcdoc', bundle);
</script>
</body></html>
"""


def probes_text(b, c):
    """The frame's script, with the run's origins in it.

    One spelling, because the **hashes a pinned policy carries are a property of
    this text** — a policy computed from a different substitution of it pins
    nothing the frame contains and the frame simply never runs.
    """
    probes = FRAME_PROBES.replace("__B__", b).replace("__C__", c)
    return probes.replace("__PNGBYTES__", json.dumps(list(PNG)))


def frame_doc(policy, b, c, report_only=False):
    probes = probes_text(b, c)
    tag = ""
    if policy:
        header = "Content-Security-Policy-Report-Only" if report_only else "Content-Security-Policy"
        tag = '<meta http-equiv="%s" content="%s">\\n' % (header, policy)
    return tag, probes


def js_string(s):
    """A JS string literal safe to sit INSIDE a `<script>` element.

    `json.dumps` is not enough: the frame's probe source contains `</script>`,
    and the HTML parser ends the *page's* script at the first one it sees — no
    error, no console message, the frame simply never gets built. That is the
    bug the first run of this probe reported as *"the frame did not run"* in all
    four scenarios, including the control, which is exactly what the control is
    for.
    """
    return json.dumps(s).replace("</", "<\\/")


def page_for(scenario, b, c):
    tag, probes = frame_doc(
        scenario["frame_policy"], b, c, scenario.get("report_only", False)
    )
    page_tag = ""
    if scenario["page_policy"]:
        page_tag = '<meta http-equiv="Content-Security-Policy" content="%s">' % scenario[
            "page_policy"
        ]
    return (
        PAGE.replace("__PAGE_POLICY__", page_tag)
        .replace("__SANDBOX__", scenario.get("sandbox", "allow-scripts allow-downloads"))
        .replace("__FRAME_POLICY__", js_string(tag))
        .replace("__PROBES__", js_string(probes))
    )


# ---------------------------------------------------------------------------
# WebDriver, over raw HTTP — no pip, no selenium package (the host contract
# is make + podman, and this runs in the image).
# ---------------------------------------------------------------------------


def wd(method, url, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        url, data=data, method=method, headers={"Content-Type": "application/json"}
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"{method} {url} → {e.code}: {e.read()[:400]!r}") from None


def new_session(base, browser):
    caps = {
        "capabilities": {
            "alwaysMatch": {
                "browserName": browser,
                "acceptInsecureCerts": True,
                **(
                    {"moz:firefoxOptions": {"args": ["-headless"]}}
                    if browser == "firefox"
                    else {"goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox"]}}
                ),
            }
        }
    }
    v = wd("POST", base + "/session", caps)["value"]
    return v["sessionId"]


def run_scenario(base, sid, origin_a, scenario, pages, b, c):
    pages["/probe.html"] = (page_for(scenario, b, c).encode(), "text/html; charset=utf-8")
    wd("POST", f"{base}/session/{sid}/url", {"url": origin_a + "/probe.html"})
    deadline = time.time() + 12
    seen = 0
    while time.time() < deadline:
        r = wd(
            "POST",
            f"{base}/session/{sid}/execute/sync",
            {"script": "return JSON.stringify(window.__R__ || {})", "args": []},
        )["value"]
        got = json.loads(r or "{}")
        n = len(got.get("probes", []))
        # The probe set is fixed; stop as soon as every one has a verdict.
        if n >= 9 and n == seen:
            return got
        seen = n
        time.sleep(0.5)
    return got


SCENARIOS = [
    {
        # ⭐ Since amendment 1 this is the PINNED floor: the frame's own script
        # by hash, and nothing else. `inline-script ran` is therefore no longer
        # a formality — it is the arm that says a real engine accepts the hashes
        # this host computes, which is what the whole corpus depends on.
        "id": "S1",
        "name": "the PINNED floor (Reach::DENY, no capability, scripts by hash)",
        "frame_policy": "pinned",
        "page_policy": "",
    },
    {
        "id": "S2",
        "name": "connect granted to B only",
        "frame_policy": None,  # filled in once the ports are known
        "page_policy": "",
    },
    {
        "id": "S3",
        "name": "connect granted to B, page says connect-src 'none'",
        "frame_policy": None,
        "page_policy": "default-src 'unsafe-inline' data: blob: *; connect-src 'none'",
    },
    {
        "id": "S4",
        "name": "NO frame policy — the control (today's shipped behaviour)",
        "frame_policy": "",
        "page_policy": "",
    },
    {
        # Is there an interim posture? Landing default-deny before the
        # declarations exist in the publisher's tree denies the apps that
        # legitimately reach the network. A report-only policy would let us
        # measure real sessions first and flip afterwards — IF a `<meta>` can
        # carry one. The spec says it cannot (`Content-Security-Policy-Report-Only`
        # is header-only, CSP §3.1); this asks the engines rather than citing it,
        # because the answer decides a shipping sequence.
        "id": "S5",
        "name": "report-only via <meta> — is an interim posture available at all?",
        "frame_policy": "pinned",
        "page_policy": "",
        "report_only": True,
    },
    {
        # ⭐⭐ THE SHELL WE SHIP, not a hypothetical page policy. S3 asked
        # whether inheritance happens with a policy invented for the question;
        # the answer was yes, and the paragraph recording it in
        # `src/app_reach.rs` then said *"our page emits none today"* on the
        # strength of a grep of `index.html`. The DESKTOP delivery has sent one
        # the whole time, from `src-tauri/tauri.conf.json`, where no grep for a
        # page CSP in the SPA was ever going to find it — so the prediction had
        # already come true in one of our two deliveries.
        #
        # The policy is READ OUT OF THAT FILE rather than copied here: a
        # scenario carrying its own copy of the subject proves the copy, which
        # is this repo's most-repeated gate failure.
        "id": "S6",
        "name": "the WIDEST policy we ship, under THE DESKTOP SHELL's own page policy",
        # ⚠ The cutover policy, not `POLICY_DENY`: on 2026-11-03 the floor
        # stopped granting `wasm` and `worker` (R5), and a scenario pinned to the
        # narrow floor would have stopped asking the shell about them while the
        # desktop went on revoking them for every app that gets them. **An
        # intersection is measured from the widest arm.** Amendment 1 widened
        # what "widest" means again: the unpinned shape, which is what an
        # `eval` declaration buys — see `widest_policy`.
        "frame_policy": "widest",
        "page_policy": None,  # filled from tauri.conf.json in main()
    },
    {
        # The other half, and the one the native gate can only assert
        # syntactically: a GRANT the person made must still reach its origin in
        # the desktop app. The shell policy names schemes rather than origins,
        # so the frame's policy stays the thing that decides WHICH origin — and
        # a shell that named only `'self'` would have voided every grant while
        # looking like it governed nothing (`'self'` is inert in an opaque
        # origin, the trap `app_reach` opens with).
        "id": "S7",
        "name": "a GRANTED origin under the desktop shell's page policy",
        "frame_policy": None,  # granted to B, filled in main()
        "page_policy": None,  # filled from tauri.conf.json in main()
    },
    {
        # ⭐ The CODE axis, added 2026-11-03 with `AE-1`. Every scenario above
        # varies the NETWORK grant; this one varies nothing else and adds the
        # one token `Requires::eval` appends. Read it against S1: the same
        # `eval-string` probe must be BLOCKED there and ALLOWED here, or the
        # host is shipping a declaration that changes nothing.
        #
        # It matters more than a usual pair because the denial is the thing
        # protecting the other 50 bundles: `'unsafe-eval'` is the token that
        # would make the whole policy decorative if it were in the floor.
        "id": "S8",
        "name": "the eval capability GRANTED (x-eval), network unchanged",
        "frame_policy": "eval",  # spliced in main()
        "page_policy": "",
    },
    {
        # ⭐ The other two words of §5.1's vocabulary, which were AMBIENT in the
        # floor until 2026-11-03 and are now per-release (R5, APP-19). Read it
        # against S1: the same `wasm-compile` and `worker-blob` probes must be
        # BLOCKED there and ALLOWED here. It is also the posture the live corpus
        # runs under while the catalog cannot declare them — so if this arm
        # fails, 9 worker apps and 5 wasm apps are dark in production.
        "id": "S9",
        "name": "the LEGACY-CATALOG CUTOVER posture — what the live 52-app corpus runs under",
        "frame_policy": "cutover",  # spliced in main()
        "page_policy": "",
    },
    {
        # ⛔⛔ **The floor this host shipped until 2026-11-03**, kept as a
        # scenario because it is the measurement behind DRAFT 3 amendment 1:
        # `eval-string` is REFUSED here and `inline-injected` is ADMITTED, and
        # they are the same capability. The pair is the evidence that a host
        # reporting `eval` off the absence of `'unsafe-eval'` reports a boundary
        # it does not have — arch's ruling, measured in two engines rather than
        # taken on the text.
        "id": "S10",
        "name": "the OLD unpinned floor — amendment 1's defect, measured",
        "frame_policy": "old-floor",
        "page_policy": "",
    },
]


def shell_page_policy():
    """`app.security.csp` out of the shipped desktop config.

    ⚠ The shell delivers it as an HTTP header and this probe delivers it as a
    `<meta>`; for INHERITANCE the two are equivalent (the frame inherits the
    embedder's *policy*, not its delivery), and `<meta>` is what a rig can do
    with a WebDriver it does not control. The native gate
    (`app_reach::tests::the_desktop_shells_page_policy_does_not_narrow_the_app_floor`)
    reads the same field, so the string cannot drift from the product without
    one of the two going red.
    """
    conf = os.path.join(HERE, "..", "..", "..", "src-tauri", "tauri.conf.json")
    with open(conf, encoding="utf-8") as f:
        return json.load(f)["app"]["security"]["csp"]


def granted_policy(origin_b, hashes):
    """`csp_for` with `connect` granted to one origin, spelled by splicing the
    pinned DENY text — the same transformation the native gate asserts.

    ⚠ **On top of the script pinning**, not instead of it: a network scenario
    whose frame cannot run its own script measures nothing, which is how a
    missing `script-src` splice presents (every arm `missing`, including the
    control's).
    """
    needle = "connect-src data: blob:;"
    assert needle in POLICY_DENY, f"the pinned policy no longer contains {needle!r}"
    return pinned_policy(hashes).replace(needle, f"connect-src data: blob: {origin_b};")


SCRIPT_DENY = "script-src 'none';"


def script_hashes(html):
    """The `'sha256-…'` sources for every inline `<script>` in `html`.

    **The same rule as `src/script_pin.rs`**, re-implemented here because a
    probe cannot call into Rust — raw text up to `</script`, read with the
    stdlib tokenizer so a comment is a comment, LF-normalised, sorted and
    deduplicated. `entity-apps`' `build.py` is a third implementation of it, and
    the three agree over the built corpus (225 hashes; the Rust census is
    `script_pin::tests::the_extraction_rule_agrees_with_the_publishers_own_policy_over_a_built_corpus`).
    """
    from html.parser import HTMLParser

    class P(HTMLParser):
        def __init__(self):
            super().__init__(convert_charrefs=False)
            self.bodies, self.cur = [], None

        def handle_starttag(self, tag, attrs):
            if tag == "script" and not dict(attrs).get("src"):
                self.cur = []

        def handle_endtag(self, tag):
            if tag == "script" and self.cur is not None:
                self.bodies.append("".join(self.cur))
                self.cur = None

        def handle_data(self, data):
            if self.cur is not None:
                self.cur.append(data)

    p = P()
    p.feed(html.replace("\r\n", "\n").replace("\r", "\n"))
    p.close()
    return sorted(
        {
            "'sha256-"
            + base64.b64encode(hashlib.sha256(b.encode("utf-8")).digest()).decode()
            + "'"
            for b in p.bodies
        }
    )


def pinned_policy(hashes):
    """The floor, with the frame document's own scripts pinned by hash —
    `ScriptSources::Pinned`, which is what a release that declared nothing gets
    since amendment 1.

    ⚠ **Every scenario needs this splice or its frame does not run at all**:
    the pinned file carries `script-src 'none'` (the denial, so a forgotten
    substitution runs nothing rather than everything), and the hashes are a
    property of the document, which only the rig knows.
    """
    assert SCRIPT_DENY in POLICY_DENY, f"the pinned policy no longer contains {SCRIPT_DENY!r}"
    return POLICY_DENY.replace(SCRIPT_DENY, "script-src " + " ".join(hashes) + ";")


def old_floor_policy():
    """⛔ **The floor this host shipped until 2026-11-03** — unpinned
    `'unsafe-inline' blob:`, no capability declared.

    It is a scenario rather than history because **it is the measurement behind
    amendment 1**: under it `eval-string` is refused and `inline-injected` is
    admitted, and those are the same capability. A host reporting `eval` off the
    absence of `'unsafe-eval'` reports a boundary it does not have.
    """
    assert SCRIPT_DENY in POLICY_DENY
    return POLICY_DENY.replace(SCRIPT_DENY, "script-src 'unsafe-inline' blob:;")


def eval_policy():
    """`csp_for` with the **eval** capability granted — the unpinned shape plus
    the token, spelled by splicing the pinned DENY text (the same transformation
    the native gate asserts).

    The splice, not a hand-written policy: a scenario carrying its own copy of
    the subject proves the copy.
    """
    assert SCRIPT_DENY in POLICY_DENY
    return POLICY_DENY.replace(SCRIPT_DENY, "script-src 'unsafe-inline' blob: 'unsafe-eval';")


def cutover_policy(hashes):
    """`Requires::legacy_catalog_cutover` + `ScriptSources::legacy_catalog_cutover`
    — **the policy the live 52-app corpus actually runs under.**

    A legacy `app/app-catalog` entry can declare nothing, so the host reads
    `wasm` and `worker` as declared and pins the payload's scripts **plus
    `blob:`** (27 of 52 bundles load the SDK recorder worklet from one). It is
    the arm that says whether the deployment still works after the floor moved.
    """
    assert SCRIPT_DENY in POLICY_DENY
    return POLICY_DENY.replace(
        SCRIPT_DENY, "script-src " + " ".join(hashes) + " blob: 'wasm-unsafe-eval';"
    ).replace("worker-src 'none';", "worker-src blob:;")


def widest_policy():
    """**The widest policy this host can emit** — the unpinned shape (what an
    `eval` declaration buys) with every capability token, worker included.

    ⚠ This, not the floor, is what the DESKTOP SHELL scenario must be measured
    against. *An intersection is measured from the widest arm*: a shell checked
    against the pinned floor would stop asking about `'unsafe-inline'`, `blob:`,
    `'wasm-unsafe-eval'` and `worker-src blob:` the day the floor narrowed, and
    the desktop would go on revoking them for every declaring app with every
    arm green. The same lesson added `wasm`+`worker` here on 2026-11-03; this is
    its second instance, one axis over.
    """
    assert SCRIPT_DENY in POLICY_DENY
    return POLICY_DENY.replace(
        SCRIPT_DENY, "script-src 'unsafe-inline' blob: 'wasm-unsafe-eval' 'unsafe-eval';"
    ).replace("worker-src 'none';", "worker-src blob:;")


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--webdriver", default="http://localhost:4444")
    ap.add_argument("--browser", default="firefox")
    ap.add_argument("--port-a", type=int, default=8701)
    ap.add_argument("--port-b", type=int, default=8702)
    ap.add_argument("--port-c", type=int, default=8703)
    ap.add_argument("--host", default="127.0.0.1")
    args = ap.parse_args(argv[1:])

    origin_a = f"http://{args.host}:{args.port_a}"
    origin_b = f"http://{args.host}:{args.port_b}"
    origin_c = f"http://{args.host}:{args.port_c}"

    pages = {}
    servers = [serve(args.port_a, pages), serve(args.port_b), serve(args.port_c)]
    base = args.webdriver.rstrip("/")

    # ⭐ The frame's own script hashes, from the exact text the frame will
    # carry. Every pinned scenario needs them or its frame does not run at all.
    hashes = script_hashes(probes_text(origin_b, origin_c))

    for s in SCENARIOS:
        if s["frame_policy"] == "pinned":
            s["frame_policy"] = pinned_policy(hashes)
        elif s["frame_policy"] == "eval":
            s["frame_policy"] = eval_policy()
        elif s["frame_policy"] == "cutover":
            s["frame_policy"] = cutover_policy(hashes)
        elif s["frame_policy"] == "widest":
            s["frame_policy"] = widest_policy()
        elif s["frame_policy"] == "old-floor":
            s["frame_policy"] = old_floor_policy()
        elif s["frame_policy"] is None:
            s["frame_policy"] = granted_policy(origin_b, hashes)
        if s["page_policy"] is None:
            s["page_policy"] = shell_page_policy()

    print(f">>> csp-probe: {args.browser} via {base}")
    print(f"    A(page)={origin_a}  B(granted)={origin_b}  C(ungranted)={origin_c}")
    print(f"    pinned DENY policy: {POLICY_DENY}")
    print(f"    the frame's own script(s): {len(hashes)} hash(es), {hashes[0]}")
    sid = new_session(base, args.browser)
    results = {}
    try:
        for s in SCENARIOS:
            got = run_scenario(base, sid, origin_a, s, pages, origin_b, origin_c)
            results[s["id"]] = got
            print(f"\n=== {s['id']} — {s['name']}")
            for p in got.get("probes", []):
                d = f"  ({p['detail']})" if p.get("detail") else ""
                print(f"    {p['probe']:16s} {p['result']}{d}")
            for v in got.get("violations", []):
                print(f"    ↳ violation: {v['directive']} blocked {v['blocked']}")
            if not got.get("probes"):
                print("    (nothing reported — the frame did not run)")
    finally:
        try:
            wd("DELETE", f"{base}/session/{sid}")
        except Exception:
            pass
        for s in servers:
            s.shutdown()

    return verdict(results)


def verdict(results):
    """What the run establishes, and the exit code. The control decides first."""

    def r(sid, probe):
        for p in results.get(sid, {}).get("probes", []):
            if p["probe"] == probe:
                return p["result"]
        return "missing"

    def blocked_by(sid, directive):
        """Did the engine report a violation of `directive` in this scenario?

        **The violation event is the direct evidence, and for two of the probes
        it is the ONLY evidence that means anything.** A `@font-face` whose
        bytes do not parse fails to load whether or not CSP allowed the fetch,
        and a nested frame that never posts could have been blocked or could
        have been slow. Reading the engine's own report of *which directive
        did it* is what keeps those two apart — the same rule the module doc
        states for a census: a failure is not a cause.
        """
        return [
            v
            for v in results.get(sid, {}).get("violations", [])
            if directive in (v.get("directive") or "")
        ]

    print("\n=== VERDICT")
    fails = []

    # 0. The control. Nothing above it means anything if this is not 'allowed'.
    ctl = r("S4", "fetch-C")
    print(f"  control (S4 unpoliced fetch to C): {ctl}")
    if ctl != "allowed":
        print(
            "  ⛔ INCONCLUSIVE — an UNPOLICED frame could not reach origin C either, so "
            "every 'blocked' in this run is the rig, not the policy. Fix the rig."
        )
        return 2

    checks = [
        ("S1 default denies connect", r("S1", "fetch-C"), "blocked"),
        ("S1 default denies image", r("S1", "img-B"), "blocked"),
        ("S1 default denies media", r("S1", "media-B"), "blocked"),
        # ⭐⭐ THE arm of this run since amendment 1: the payload's own script,
        # admitted by a hash THIS HOST computed, in a real engine. If it reds,
        # the pinned floor serves blank apps — and the three implementations
        # that agree on the digest offline all agree about the wrong thing.
        ("S1 the PINNED floor still runs the payload's own script", r("S1", "inline-script"), "ran"),
        ("S1 floor keeps blob images", r("S1", "img-blob"), "allowed"),
        # ⭐ Amendment 1's class, both routes. A release that declared nothing
        # may not assemble code: not from a string into a `<script>`, and not
        # from a blob. These are the arms the OLD floor admitted (S10).
        ("S1 the floor DENIES a script assembled from a string", r("S1", "inline-injected"), "blocked"),
        ("S1 the floor DENIES a script loaded from a blob", r("S1", "script-blob"), "blocked"),
        # ⛔ R5, 2026-11-03: these two were "floor keeps …" until §5.1 gave them
        # a vocabulary. A release that declared nothing gets NEITHER, and S9 is
        # the arm that says the declaration turns them back on.
        ("S1 the floor DENIES wasm to a release that did not ask", r("S1", "wasm-compile"), "blocked"),
        ("S1 the floor DENIES a blob worker", r("S1", "worker-blob"), "blocked"),
        # ⚠ **This arm INVERTED on 2026-11-03** (amendment 1). A `blob:`
        # AudioWorklet module is `script-src blob:`, which the amendment rules
        # IS `eval` — so a release that declared nothing no longer gets it, and
        # the 27 bundles that record keep it through the dated legacy cutover
        # (S9) until the catalog can declare. `A-111` is the open question.
        ("S1 the floor DENIES a blob AudioWorklet module", r("S1", "worklet-blob"), "blocked"),
        ("S1 floor keeps a fetch of own bytes", r("S1", "fetch-blob"), "allowed"),
        ("S2 a granted origin is reached", r("S2", "fetch-B"), "allowed"),
        ("S2 an ungranted origin is not", r("S2", "fetch-C"), "blocked"),
        ("S2 a connect grant is not an image grant", r("S2", "img-B"), "blocked"),
        # ⭐⭐ S6 — the desktop delivery. Each of these was MEASURED LOST under
        # the shell policy as shipped before 2026-11-01, in Firefox 149: the
        # frame's own floor grants them and the page's policy did not, so the
        # intersection revoked them in the desktop app and nowhere else. There
        # is nothing to decide here, which is why they are checks and not
        # questions like S3 — the shell is ours.
        ("S6 the shell still runs the app at all", r("S6", "inline-script"), "ran"),
        ("S6 the shell keeps blob images", r("S6", "img-blob"), "allowed"),
        # ⚠ S6 now runs the CUTOVER policy, which is what the live corpus gets.
        # These two therefore still read "keeps": the frame grants them, and the
        # question is only whether the shell takes them away again.
        ("S6 the shell keeps wasm WHEN THE FRAME GRANTS IT", r("S6", "wasm-compile"), "allowed"),
        ("S6 the shell keeps a blob worker WHEN THE FRAME GRANTS IT", r("S6", "worker-blob"), "allowed"),
        ("S6 the shell keeps blob audio worklets", r("S6", "worklet-blob"), "allowed"),
        ("S6 the shell keeps a fetch of own bytes", r("S6", "fetch-blob"), "allowed"),
        # …and it must still DENY what the floor denies. A repair that widened
        # the shell until the frame could reach the network would have traded
        # the defect for a worse one, and this is the line that would catch it.
        ("S6 the shell does not grant the network", r("S6", "fetch-C"), "blocked"),
        ("S7 a grant still reaches its origin on the desktop", r("S7", "fetch-B"), "allowed"),
        ("S7 and an ungranted origin still does not", r("S7", "fetch-C"), "blocked"),
        # ⭐ The code axis, both arms. The DENIAL is the load-bearing one: it is
        # what the other 50 bundles are protected by, and it is the assertion
        # that would have to be deliberately deleted.
        ("S1 the floor DENIES a runtime-string eval", r("S1", "eval-string"), "blocked"),
        ("S8 a declared app (x-eval) MAY eval", r("S8", "eval-string"), "allowed"),
        # …and the grant is the SHAPE, which is what amendment 1 says it is:
        # a declaring release may also assemble a script and load one from a
        # blob. Three arms for one capability, which is the point.
        ("S8 a declared app MAY assemble a script", r("S8", "inline-injected"), "allowed"),
        ("S8 a declared app MAY load a blob script", r("S8", "script-blob"), "allowed"),
        ("S8 and the eval grant is not a network grant", r("S8", "fetch-C"), "blocked"),
        # ⭐ S9 — the other two words, and the posture the live 52-app corpus
        # runs under. If either of these reds, 9 worker apps and 5 wasm apps are
        # dark in production, not in a hypothetical.
        ("S9 a release requiring wasm MAY compile it", r("S9", "wasm-compile"), "allowed"),
        ("S9 a release requiring worker MAY start one", r("S9", "worker-blob"), "allowed"),
        ("S9 and neither is an eval grant", r("S9", "eval-string"), "blocked"),
        ("S9 nor a network grant", r("S9", "fetch-C"), "blocked"),
        # ⭐⭐ The cutover posture IS the production posture, so these four are
        # the arms that say the live 52-app deployment still works after the
        # floor moved: its own scripts run, its worklet loads (27 bundles
        # record through one), and the half the pinning takes away — an
        # assembled script — is gone.
        ("S9 the live corpus's own scripts still run", r("S9", "inline-script"), "ran"),
        ("S9 the cutover keeps the blob AudioWorklet module", r("S9", "worklet-blob"), "allowed"),
        ("S9 and it still DENIES a script assembled from a string", r("S9", "inline-injected"), "blocked"),
        # ⛔⛔ S10 — **the measurement behind amendment 1.** Under the floor
        # this host shipped until 2026-11-03, the engine refuses `eval` and
        # admits an assembled script. Same capability, two verdicts: the
        # refusal was about a token, not a boundary. If the second arm ever
        # reads 'blocked' then this scenario has stopped being the old floor
        # and the pair proves nothing.
        ("S10 the old floor refused the eval TOKEN", r("S10", "eval-string"), "blocked"),
        ("S10 …and admitted an assembled script anyway", r("S10", "inline-injected"), "allowed"),
        ("S10 …and a blob script", r("S10", "script-blob"), "allowed"),
    ]
    for name, got, want in checks:
        ok = got == want
        print(f"  {'✅' if ok else '❌'} {name}: {got} (want {want})")
        if not ok:
            fails.append(name)

    # S5 is a QUESTION too, and it decides a shipping sequence rather than a
    # design: is there an interim posture between "wide open" and "deny every
    # app whose publisher has not declared yet"?
    s5_fetch, s5_viol = r("S5", "fetch-C"), len(results.get("S5", {}).get("violations", []))
    print(
        f"  ❓ S5 report-only via <meta> — fetch to C: {s5_fetch}, violations reported: {s5_viol}\n"
        f"       'allowed' + 0 ⇒ a <meta> cannot carry a report-only policy AT ALL: the tag is\n"
        f"         ignored whole, so there is no measure-first mode and no interim posture. The\n"
        f"         choice is enforce or don't, and it has to be a deployment switch.\n"
        f"       'allowed' + >0 ⇒ report-only works: measure real sessions, then flip."
    )

    # `AE-2` and `B-67` are QUESTIONS keyed on the violation event, for the
    # reason `blocked_by` states: the load result alone cannot tell a CSP
    # refusal from a font that does not parse or a frame that was slow.
    font_v = blocked_by("S1", "font")
    print(
        f"  ❓ AE-2 a run-time `@font-face` with a `data:` src (pdf-tools' shape) under the "
        f"widened floor — font-src violations: {len(font_v)}, load: {r('S1', 'font-data')}\n"
        f"       0 violations ⇒ `font-src data: blob:` admits it; the AE-2 widening holds.\n"
        f"       ≥1 ⇒ the floor still refuses a local font and `pdf-tools`' fallback path is dark.\n"
        f"       ⚠ `load: blocked` with 0 violations is the EXPECTED reading: the stub's base64\n"
        f"         is not a parseable font, so the load fails for a reason CSP has nothing to do\n"
        f"         with. FALSIFIED 2026-11-03 (Firefox 149): pinning the policy back to\n"
        f"         `font-src 'none'` and re-running produced `violation: font-src blocked data`,\n"
        f"         so this arm does see a refusal when there is one."
    )
    # B-67, read as a PAIR — and **read in S8, not S1**, since 2026-11-03.
    # IADE is the only bundle in the corpus that builds a nested `srcdoc`, it
    # declares `x-eval`, and a declaring release gets the UNPINNED shape: S8 is
    # the policy it actually runs under. The URL arm is the control and says
    # whether this rig can see a frame refusal at all.
    #
    # ⚠⚠ **And the S1 arm now answers a different question, which is the finding
    # of this run:** under a PINNED policy the generated child's own script is
    # not in the hash list, and a local-scheme child inherits the policy — so
    # the child does not run, for a `script-src` reason and not a `frame-src`
    # one. That is amendment 1 being consistent (*"code a payload assembles is
    # eval"*), and it means **a payload that generates documents with scripts
    # needs `eval`**. One bundle does, and it declares it.
    srcdoc, ctl_frame = r("S8", "nested-srcdoc"), r("S8", "nested-url")
    print(
        f"  ❓ B-67 nested frames under `frame-src 'none'`, in IADE's own shape (S8, which\n"
        f"       declares x-eval ⇒ the unpinned script shape) — "
        f"srcdoc child: {srcdoc} · URL child (the control): {ctl_frame} · "
        f"frame-src violations: {len(blocked_by('S8', 'frame'))}\n"
        f"       srcdoc 'allowed' + control 'missing' ⇒ ⭐ `frame-src` governs a URL child and\n"
        f"         NOT an `about:srcdoc` one: IADE's preview frames run, the floor's denial\n"
        f"         costs the corpus nothing, and the rig is demonstrably able to see a block.\n"
        f"       srcdoc 'missing' ⇒ the floor BREAKS IADE: landing x-eval was necessary and not\n"
        f"         sufficient, and the next directive over has to be decided.\n"
        f"       control 'allowed' ⇒ ⛔ this pair is INCONCLUSIVE whatever the srcdoc arm says —\n"
        f"         `frame-src` is governing nothing here and the rig cannot see a frame block.\n"
        f"       ⚠ `onload` is NOT either arm's verdict (srcdoc: {r('S8', 'nested-srcdoc-onload')}, "
        f"url: {r('S8', 'nested-url-onload')}): a refused frame gets `about:blank` and fires it\n"
        f"         anyway. Both arms report by POSTING, which only a child that ran can do.\n"
        f"       ⇒ under the PINNED floor the same child reports {r('S1', 'nested-srcdoc')!r}: a\n"
        f"         generated document's scripts are not the release's scripts, so pinning\n"
        f"         refuses them. A publisher that builds documents declares `eval`."
    )

    # S3 is a QUESTION, not a check: whichever way it comes out is the answer to
    # "does a srcdoc frame inherit the embedder's policy", and both answers are
    # load-bearing for us.
    s3 = r("S3", "fetch-B")
    print(
        f"  ❓ S3 inheritance — frame granted B, page says connect-src 'none': {s3}\n"
        f"       'blocked' ⇒ the embedder's policy NARROWS the frame's: a page CSP we add "
        f"later silently reduces every app's granted reach.\n"
        f"       'allowed' ⇒ it does NOT inherit, and a page policy cannot be our backstop."
    )

    if fails:
        print(f"\n  {len(fails)} check(s) failed: {', '.join(fails)}")
        return 1
    print("\n  every check passed, and the control holds")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
