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
| S1 | derived from `Reach::DENY` | none | the default denies all three kinds, and the floor still runs the app |
| S2 | `connect` granted to origin B | none | a grant in one kind is that kind only (the draft's APP-5 / APP-6) |
| S3 | `connect` granted to origin B | `connect-src 'none'` | **inheritance** — does the embedder's policy narrow the frame's? |
| S4 | **none** | none | **the control** |
| S5 | derived, report-only | none | is a measure-first posture available via `<meta>` at all? |
| S6 | derived from `Reach::DENY` | **the desktop shell's own, read from `src-tauri/tauri.conf.json`** | ⭐ does the delivery we ship on the desktop revoke what the floor grants? |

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


def frame_doc(policy, b, c, report_only=False):
    probes = FRAME_PROBES.replace("__B__", b).replace("__C__", c)
    probes = probes.replace("__PNGBYTES__", json.dumps(list(PNG)))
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
        "id": "S1",
        "name": "derived from Reach::DENY, no page policy",
        "frame_policy": POLICY_DENY,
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
        "frame_policy": POLICY_DENY,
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
        "name": "the floor under THE DESKTOP SHELL's own page policy",
        "frame_policy": POLICY_DENY,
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


def granted_policy(origin_b):
    """`csp_for` with `connect` granted to one origin, spelled by splicing the
    pinned DENY text — the same transformation the native gate asserts."""
    needle = "connect-src data: blob:;"
    assert needle in POLICY_DENY, f"the pinned policy no longer contains {needle!r}"
    return POLICY_DENY.replace(needle, f"connect-src data: blob: {origin_b};")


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

    for s in SCENARIOS:
        if s["frame_policy"] is None:
            s["frame_policy"] = granted_policy(origin_b)
        if s["page_policy"] is None:
            s["page_policy"] = shell_page_policy()

    print(f">>> csp-probe: {args.browser} via {base}")
    print(f"    A(page)={origin_a}  B(granted)={origin_b}  C(ungranted)={origin_c}")
    print(f"    pinned DENY policy: {POLICY_DENY}")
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
        ("S1 floor still runs the app", r("S1", "inline-script"), "ran"),
        ("S1 floor keeps blob images", r("S1", "img-blob"), "allowed"),
        ("S1 floor keeps wasm", r("S1", "wasm-compile"), "allowed"),
        ("S1 floor keeps blob workers", r("S1", "worker-blob"), "allowed"),
        ("S1 floor keeps blob audio worklets", r("S1", "worklet-blob"), "allowed"),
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
        ("S6 the shell keeps wasm", r("S6", "wasm-compile"), "allowed"),
        ("S6 the shell keeps blob workers", r("S6", "worker-blob"), "allowed"),
        ("S6 the shell keeps blob audio worklets", r("S6", "worklet-blob"), "allowed"),
        ("S6 the shell keeps a fetch of own bytes", r("S6", "fetch-blob"), "allowed"),
        # …and it must still DENY what the floor denies. A repair that widened
        # the shell until the frame could reach the network would have traded
        # the defect for a worse one, and this is the line that would catch it.
        ("S6 the shell does not grant the network", r("S6", "fetch-C"), "blocked"),
        ("S7 a grant still reaches its origin on the desktop", r("S7", "fetch-B"), "allowed"),
        ("S7 and an ungranted origin still does not", r("S7", "fetch-C"), "blocked"),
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
