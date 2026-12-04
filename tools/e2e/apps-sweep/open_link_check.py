#!/usr/bin/env python3
"""`?open=` — a link opens the app it names, in a fresh browser (B-134 increment 1).

    python3 tools/e2e/apps-sweep/open_link_check.py http://host:8620/ [--webdriver=http://localhost:4481]
        [--named=<id>@<publisher-peer-id>]

Four checks, each in a FRESH browser profile (a link is opened by somebody who
has never been here):

1. *Link to this app*: the first card's details view shows a link; opening that
   link runs the app it names (the frame's title is the app id).
2. `?open=app:<id>` for that same id, typed by hand — the short form.
3. `--named=<id>@<peer>`: the publisher-named form runs that publisher's app.
4. `?open=nonsense`: nothing opens, and the shell still draws.
5. Reload the same `?open=app:<id>` twice in ONE profile: the app still runs
   and the window count does not grow — the restored window is re-aimed, not
   stacked on (found in review 2026-11-12 (e)).

Exit 0 when every check that ran holds.
"""
import re
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
SHELL = "const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    base = next((a.split("=", 1)[1] for a in argv if a.startswith("--webdriver=")), probe.WEBDRIVER).rstrip("/")
    named = next((a.split("=", 1)[1] for a in argv if a.startswith("--named=")), None)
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

    def fresh(address):
        """A new profile at `address`; returns (js, close)."""
        sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

        def js(src, args=None):
            return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

        probe.wd("POST", f"{base}/session/{sid}/url", {"url": address})
        poll(lambda: js(SHELL), 40)
        return js, lambda: probe.wd("DELETE", f"{base}/session/{sid}")

    def running(js, budget=45):
        return poll(lambda: js(SR + "const f=sr.querySelector('iframe.gm-frame');return f?f.getAttribute('title'):null"), budget)

    fails = []

    # 1. Link to this app, read off the details view.
    js, close = fresh(url)
    try:
        js(probe.OPEN_WINDOW, ["+ apps"])
        poll(lambda: js(SR + "return sr.querySelectorAll('.app-card').length"), 40)
        time.sleep(3)
        js(SR + "const d=sr.querySelector('[data-control=\"details\"]');if(d)d.click();")
        link = poll(lambda: js(SR + "const r=sr.querySelector('[data-field=\"apps-app-link\"] code');return r?r.textContent:null"), 20)
    finally:
        close()
    print(f"  1. details view shows: {link!r}")
    m = re.search(r"[?&]open=app:([a-z0-9-]+)", link or "")
    if not m:
        fails.append(f"the details view showed no app link ({link!r})")
        app_id = None
    else:
        app_id = m.group(1)
        js, close = fresh(link)
        try:
            got = running(js)
        finally:
            close()
        print(f"     opened in a fresh browser: running {got!r}")
        if got != app_id:
            fails.append(f"the copied link {link!r} ran {got!r}, not {app_id!r}")

    # 2. The short form, typed.
    if app_id:
        js, close = fresh(f"{url}?open=app:{app_id}")
        try:
            got = running(js)
        finally:
            close()
        print(f"  2. ?open=app:{app_id}: running {got!r}")
        if got != app_id:
            fails.append(f"?open=app:{app_id} ran {got!r}")

    # 3. The publisher-named form.
    if named:
        want = named.split("@", 1)[0]
        js, close = fresh(f"{url}?open=app:{named}")
        try:
            got = running(js)
        finally:
            close()
        print(f"  3. ?open=app:{named}: running {got!r}")
        if got != want:
            fails.append(f"?open=app:{named} ran {got!r}")
    else:
        print("  3. skipped: no --named=<id>@<peer> given")

    # 4. Nonsense opens nothing, and costs nothing.
    js, close = fresh(f"{url}?open=nonsense&open=app:Not%20An%20Id")
    try:
        drew = js(SHELL)
        got = running(js, budget=8)
    finally:
        close()
    print(f"  4. ?open=nonsense: shell drew={drew} running={got!r}")
    if not drew:
        fails.append("a link naming nothing stopped the shell drawing")
    if got:
        fails.append(f"a link naming nothing ran {got!r}")

    # 5. A reload re-aims the restored window; it does not stack another.
    if app_id:
        address = f"{url}?open=app:{app_id}"
        count = SR + "return sr.querySelectorAll('section.window').length"
        sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

        def js5(src, args=None):
            return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

        counts, runs = [], []
        try:
            for _ in range(3):
                probe.wd("POST", f"{base}/session/{sid}/url", {"url": address})
                poll(lambda: js5(SHELL), 40)
                runs.append(running(js5))
                time.sleep(5)  # the window index persists on a debounce
                counts.append(js5(count))
        finally:
            probe.wd("DELETE", f"{base}/session/{sid}")
        print(f"  5. three loads of {address}: windows {counts}, running {runs}")
        if any(r != app_id for r in runs):
            fails.append(f"a reload of ?open=app:{app_id} ran {runs}")
        if len(set(counts)) != 1:
            fails.append(f"each reload of the same link added a window: {counts}")

    for f in fails:
        print("  ✗", f)
    print("OPEN-LINK:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
