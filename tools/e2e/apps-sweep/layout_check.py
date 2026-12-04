#!/usr/bin/env python3
"""`startup` and `?layout=` — the deployment document's step lists (B-134 increment 2).

    python3 tools/e2e/apps-sweep/layout_check.py http://host:8620/ [--webdriver=http://localhost:4481]
        [--layout=tour] [--apps=wordsmith,radio]

Against a preview whose document declares a `startup` and a layout
(`make preview SCENARIO=curated`):

1. A FIRST visit opens the startup's windows: more windows than a profile
   with no startup would show, and the count holds across two reloads —
   `startup` is not re-applied over the windows the restore put back.
2. `?layout=<name>` in a fresh profile runs every app the layout names, each
   in its own window.
3. `?layout=<a name the document does not declare>` opens nothing, and the
   shell still draws.

Exit 0 when every check holds.
"""
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
SHELL = "const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"
WINDOWS = SR + "return sr.querySelectorAll('section.window').length"
FRAMES = SR + "return [...sr.querySelectorAll('iframe.gm-frame')].map(f=>f.getAttribute('title')).filter(Boolean).sort()"


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = lambda k, d: next((a.split("=", 1)[1] for a in argv if a.startswith(f"--{k}=")), d)  # noqa: E731
    base = opt("webdriver", probe.WEBDRIVER).rstrip("/")
    layout = opt("layout", "tour")
    want = sorted(opt("apps", "wordsmith,radio").split(","))
    url = url.split("?")[0].rstrip("/") + "/"
    caps = {"capabilities": {"alwaysMatch": {
        "browserName": "firefox",
        "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]},
    }}}

    def poll(fn, budget, every=0.5):
        t0 = time.time()
        while time.time() - t0 < budget:
            v = fn()
            if v:
                return v
            time.sleep(every)
        return None

    def session():
        sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

        def js(src, args=None):
            return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

        def go(address):
            probe.wd("POST", f"{base}/session/{sid}/url", {"url": address})
            poll(lambda: js(SHELL), 40)

        return js, go, lambda: probe.wd("DELETE", f"{base}/session/{sid}")

    fails = []

    # 1. A first visit opens the startup; reloads restore, they do not re-open.
    js, go, close = session()
    counts = []
    try:
        for _ in range(3):
            go(url)
            time.sleep(6)  # the startup's window, then the index's debounced persist
            counts.append(js(WINDOWS))
    finally:
        close()
    print(f"  1. three loads of {url}: windows {counts}")
    if not counts[0]:
        fails.append(f"a first visit opened no window ({counts}) — the startup did not run")
    if len(set(counts)) != 1:
        fails.append(f"the startup ran again over a returning profile's windows: {counts}")

    # 2. ?layout=<name> runs every app it names.
    js, go, close = session()
    try:
        go(f"{url}?layout={layout}")
        got = poll(lambda: (lambda f: f if f == want else None)(js(FRAMES)), 60) or js(FRAMES)
        windows = js(WINDOWS)
    finally:
        close()
    print(f"  2. ?layout={layout}: running {got}, windows {windows}")
    if got != want:
        fails.append(f"?layout={layout} ran {got}, not {want}")

    # 3. A layout nobody declared opens nothing extra.
    js, go, close = session()
    try:
        go(f"{url}?layout=no-such-layout")
        time.sleep(6)
        drew, frames, windows = js(SHELL), js(FRAMES), js(WINDOWS)
    finally:
        close()
    print(f"  3. ?layout=no-such-layout: shell drew={drew} running={frames} windows={windows}")
    if not drew:
        fails.append("an undeclared layout stopped the shell drawing")
    if frames:
        fails.append(f"an undeclared layout ran {frames}")
    if counts and windows != counts[0]:
        fails.append(f"an undeclared layout changed what a first visit opens: {windows} vs {counts[0]}")

    for f in fails:
        print("  ✗", f)
    print("LAYOUT:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
