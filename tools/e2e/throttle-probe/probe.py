#!/usr/bin/env python3
"""G7 / W7 — does a window's PLACEMENT change whether what is inside it is RUNNING?

The operator's ruling made this a **requirement**, not a question:
*a window's placement does not change whether what is inside it is running*
(`REFERENCE-WINDOW-PLACEMENT.md` G7). A window that is minimized, benched or on
another desk is `display: none` with its document intact — so the question is
what the engine does to that document's clocks. The measurement asked for was
*"two engines, a real machine, and a number."* This is it.

    make e2e-grid GRID_PORT=4481                       # firefox
    python3 tools/e2e/throttle-probe/probe.py http://localhost:8093/ --app=Clock
    python3 tools/e2e/throttle-probe/probe.py http://localhost:8093/ --app=Clock \
        --browser=chrome --webdriver=http://localhost:4492

Needs a deployment carrying a **real app** — see `tools/e2e/apps-sweep/probe.py`
for how to build one. ⚠ **The baked `demo-apps` calculator cannot answer this**:
nothing in it is running, which is exactly why the desktop probe's app phase
could only check element identity (`G7`, *"the machine is not"*).

## Method, and the one thing that makes it work

A reporter is injected **into the app document** (we switch into the frame to do
it) counting that document's own `requestAnimationFrame` callbacks and
`setInterval` ticks, and posting a sample to the host page every 250 ms. **The
host page stays visible the whole time**, so the timeline survives the window
being hidden — a probe that tried to read the counters *after* restoring would
measure the catch-up, not the gap.

`--patch-hidden` swaps the `.window.hidden` rule for an offscreen-but-rendered
one at runtime, which is how the candidate repair was costed without shipping it.

## Measured 2026-11-01 — `Clock` from the real corpus, Firefox 149 · Chrome 153

**`setInterval(…, 50)`: 20 /s asked, ~20 /s delivered, in EVERY arm of EVERY run
— 25 runs, both engines, visible and hidden alike.** Timers are not throttled.

`requestAnimationFrame`, as a share of the visible 60 /s:

| hidden by | Firefox 149 | Chrome 153 |
|---|---|---|
| `display: none` (**as shipped**) | **0 /s — 5 / 5 runs** | **0 /s in 8 runs, 60 /s in 3** |
| offscreen-but-rendered (`--patch-hidden`) | **1 /s — 3 / 3 runs** | **0 /s — 3 / 3 runs** |

⇒ **Three findings, and the first two contradict what was written down.**

1. **Timers keep running.** `style.rs` and `REFERENCE-WINDOW-PLACEMENT.md` both
   said *"timers and rAF are throttled, so a minimized VM pauses"*. A v86 VM runs
   on timers: it **does not pause**. Both halves of that sentence were wrong.
2. **`rAF` does not throttle, it STOPS** — 0 /s, not a reduced rate.
3. ⛔ **The requirement cannot be met from CSS, in either direction.** The
   candidate repair buys 1 Hz on Firefox and **nothing at all** on Chrome, which
   throttles by intersection and so stops an offscreen frame too — while costing
   layout and paint for every hidden window on a surface that holds 28. There is
   no CSS posture that keeps an unrendered app animating.

⚠⚠ **Chrome is INTERMITTENT and that is the worst of the three outcomes for the
rule this measures, which is about PREDICTABILITY.** The sequence, in run order,
is `60 · 0 · 0 · 60 · 0 · 0 · 0 · 0 · 0 · 60 · 0` — 3 of 11 at full rate,
clustered, and **not** explained by the instrument's own `AudioContext` (2/6 with
it, 1/5 without). ⇒ **Do not conclude this item from one run per engine.** The
first two runs of this probe read as *"both engines agree to the digit"* and that
sentence was already written down when the third run contradicted it. The repo's
own rule applies to its own instrument: for a bimodal outcome, count to at least
8 and write the sequence, not the tally (`GOTCHAS.md`, Apps & embedded programs).

⚠ **The audio column is INCONCLUSIVE and is printed anyway.** The probe builds
its own `AudioContext` to sample `currentTime`, and autoplay policy leaves it
`suspended` without a user gesture, so it never advances in any arm — it says
nothing about whether a *playing* app keeps playing. The timer result is the
load-bearing one: audio runs off the audio device, not off `rAF`.
"""
import json
import sys
import time
import urllib.request

ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"


def wd(method, url, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return json.loads(r.read() or b"{}")


HOST_COLLECTOR = """
window.__tl = [];
window.addEventListener('message', function (e) {
  if (e.data && e.data.kind === 'tick') window.__tl.push(e.data);
});
return 'collecting';
"""

# Injected INTO the app document. These are the APP's clocks, which is what the
# requirement is about — the host page's own rAF keeps running either way, so a
# counter on this side would have answered the wrong question.
FRAME_REPORTER = """
window.__raf = 0; window.__timer = 0;
// ⚠ **BUILDING THIS CHANGES THE SUBJECT IN CHROME — `--no-audio` turns it off,
// and the reason it is a flag rather than a fixed choice is measured.** Chrome
// does not throttle a document it believes is doing audio work, so an
// `AudioContext` constructed by the instrument can keep `rAF` alive in the
// hidden arm and the probe then reports the platform it created. Firefox is
// indifferent to it. See the docstring's sequence table.
if (!arguments[0]) {
  try {
    const ac = new (window.AudioContext || window.webkitAudioContext)();
    const osc = ac.createOscillator(); const g = ac.createGain();
    g.gain.value = 0.0001; osc.connect(g); g.connect(ac.destination); osc.start();
    window.__ac = ac;
  } catch (e) { window.__ac = null; }
} else { window.__ac = null; }
(function loop() { window.__raf++; requestAnimationFrame(loop); })();
setInterval(function () { window.__timer++; }, 50);
setInterval(function () {
  parent.postMessage({kind: 'tick', t: Math.round(performance.now()),
                      raf: window.__raf, timer: window.__timer,
                      audio: window.__ac ? Math.round(window.__ac.currentTime * 1000) : -1,
                      astate: window.__ac ? window.__ac.state : 'none'}, '*');
}, 250);
return 'reporting';
"""

SPAWN = """
const sr = document.getElementById('dom-layer').shadowRoot;
const want = arguments[0].toLowerCase();
const b = [...sr.querySelectorAll('.command-palette button')]
  .find(x => (x.textContent||'').toLowerCase().includes(want));
if (!b) return 'no palette entry ' + want;
b.click(); return 'spawned ' + want;
"""

# Radio rows, not a <select> — a click is what a person does and what the
# listener is bound to (the desktop probe earned that note).
SET_MODE = """
const sr = document.getElementById('dom-layer').shadowRoot;
const r = [...sr.querySelectorAll('input[type=radio]')].find(x =>
  (x.getAttribute('name')||'').startsWith('windowing-mode')
  && x.getAttribute('value') === arguments[0]);
if (!r) return 'no mode radio ' + arguments[0];
r.click(); return 'mode ' + arguments[0];
"""

LAUNCH = """
const sr = document.getElementById('dom-layer').shadowRoot;
const want = arguments[0].toLowerCase();
const c = [...sr.querySelectorAll('.app-card')]
  .find(x => (x.textContent||'').trim().toLowerCase().startsWith(want));
if (!c) return 'no app card starting with ' + want;
c.click(); return 'launched ' + want;
"""

FRAME_EL = """
const sr = document.getElementById('dom-layer').shadowRoot;
return sr.querySelector('iframe.gm-frame') || sr.querySelector('iframe');
"""

STATE = """
const sr = document.getElementById('dom-layer').shadowRoot;
const w = sr.querySelector('.window');
const f = sr.querySelector('iframe.gm-frame') || sr.querySelector('iframe');
const r = f ? f.getBoundingClientRect() : null;
return {winClass: w ? w.className : null,
        winDisplay: w ? getComputedStyle(w).display : null,
        frameBox: r ? [Math.round(r.width), Math.round(r.height)] : null,
        samples: (window.__tl || []).length};
"""

MINIMIZE = """
const sr = document.getElementById('dom-layer').shadowRoot;
const b = sr.querySelector('.window header .winctl');
if (!b) return 'no window control';
b.click(); return 'minimized';
"""

RESTORE = """
const sr = document.getElementById('dom-layer').shadowRoot;
const b = sr.querySelector('.tb-win');
if (!b) return 'no taskbar button';
b.click(); return 'restored';
"""

# The candidate repair, applied at runtime so its cost can be measured before
# anybody ships it: keep the window RENDERED and move it off screen.
PATCH_HIDDEN = """
const sr = document.getElementById('dom-layer').shadowRoot;
const st = document.createElement('style');
st.textContent = `.window.hidden { display: flex !important; visibility: hidden;
  position: absolute !important; left: -20000px !important; top: 0 !important;
  width: 1200px !important; height: 700px !important; pointer-events: none; }`;
sr.appendChild(st);
return 'patched .window.hidden → offscreen-but-rendered';
"""

TIMELINE = "return window.__tl || [];"


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = lambda n, d: next((a.split("=", 1)[1] for a in argv if a.startswith(f"--{n}=")), d)
    app = opt("app", "Clock")
    hold = float(opt("hold", "8"))
    browser = opt("browser", "firefox")
    base = opt("webdriver", "http://localhost:4481").rstrip("/")
    patch = "--patch-hidden" in argv
    no_audio = "--no-audio" in argv

    caps = {"capabilities": {"alwaysMatch": {
        "browserName": browser,
        "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]},
        "goog:chromeOptions": {"args": ["--headless=new", "--window-size=1400,1000",
                                        "--no-sandbox"]},
    }}}
    sid = wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return wd("POST", f"{base}/session/{sid}/execute/sync",
                  {"script": src, "args": args or []})["value"]

    tl = []
    try:
        wd("POST", f"{base}/session/{sid}/url", {"url": url})
        for _ in range(40):
            time.sleep(0.5)
            if js("const h=document.getElementById('dom-layer');"
                  "return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"):
                break
        else:
            print("!! the shell never drew a command palette")
            return 1
        # Desktop mode is the one where a non-current window is `display:none`,
        # and it is reached through the REAL Settings control, not a tree write.
        print(js(SPAWN, ["settings"]))
        time.sleep(3)
        print(js(SET_MODE, ["desktop"]))
        time.sleep(2)
        print(js(SPAWN, ["apps"]))
        time.sleep(4)
        print(js(LAUNCH, [app]))
        time.sleep(6)
        print(js(HOST_COLLECTOR))
        el = js(FRAME_EL)
        if not isinstance(el, dict):
            print(f"!! no app frame — did {app!r} launch? ({el})")
            return 1
        wd("POST", f"{base}/session/{sid}/frame",
           {"id": {ELEMENT_KEY: list(el.values())[0]}})
        print(js(FRAME_REPORTER, [no_audio]))
        wd("POST", f"{base}/session/{sid}/frame/parent", {})
        if patch:
            print(js(PATCH_HIDDEN))
        time.sleep(3)
        print("visible :", json.dumps(js(STATE)))
        at_min = len(js(TIMELINE))
        print(js(MINIMIZE))
        time.sleep(hold)
        print("hidden  :", json.dumps(js(STATE)))
        at_res = len(js(TIMELINE))
        print(js(RESTORE))
        time.sleep(3)
        tl = js(TIMELINE)
        print("restored:", json.dumps(js(STATE)))
    finally:
        try:
            wd("DELETE", f"{base}/session/{sid}")
        except Exception:
            pass

    if not tl:
        print("!! no timeline — the reporter never ran, so nothing here is a measurement")
        return 1

    def span(a, b, label):
        if b <= a or b > len(tl):
            print(f"  {label:10} no samples")
            return None
        first, last = tl[a], tl[b - 1]
        dt = (last["t"] - first["t"]) / 1000.0 or 1e-9
        draf, dtim = last["raf"] - first["raf"], last["timer"] - first["timer"]
        dau = (last.get("audio", -1) - first.get("audio", -1)) / 1000.0
        print(f"  {label:10} wall≈{dt:5.1f}s  rAF {draf:5d} ({draf / dt:6.1f}/s)"
              f"  timer {dtim:5d} ({dtim / dt:6.1f}/s)"
              f"  audio+{dau:4.1f}s ({last.get('astate')})  n={b - a}")
        return draf / dt, dtim / dt

    print(f"\n=== {browser}, app={app}, {'OFFSCREEN-PATCHED' if patch else 'as shipped'}"
          f"{', no-audio' if no_audio else ''} — {len(tl)} samples")
    vis = span(0, at_min, "VISIBLE")
    hid = span(at_min, at_res, "HIDDEN")
    span(at_res, len(tl), "RESTORED")
    if vis and hid:
        print(f"\n  rAF survives hiding: {hid[0] / vis[0] * 100:5.1f}% of visible rate")
        print(f"  timers survive hiding: {hid[1] / vis[1] * 100:5.1f}% of visible rate")
        print("  ⚠ the audio column is INCONCLUSIVE unless the state reads 'running' — "
              "autoplay policy suspends a context built without a user gesture")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
