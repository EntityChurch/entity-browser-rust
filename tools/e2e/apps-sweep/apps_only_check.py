#!/usr/bin/env python3
"""A publisher a domain lists for its APPS only is not asked for its sites at boot,
and its apps are on My apps (B-257 chunk 4).

On `make preview SCENARIO=curated`, landing lists `media` with `register_apps`.
Measured off the browser's own resource timing, so nothing about the server's
logging matters:

1. a fresh visit makes NO request under the apps-only origin whose path names
   `sites` (no `sites.list`, no site manifest) within the settle window;
2. My apps carries at least one card published by that origin's peer.

    python3 tools/e2e/apps-sweep/apps_only_check.py http://host:8600/ \\
        --apps-only=http://host:8601 [--webdriver=http://localhost:4466]

Exit 0 when both hold. Before the fix this check measured 4 site requests.
"""
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    apps_only = next((a.split("=", 1)[1] for a in argv if a.startswith("--apps-only=")), None)
    if not url or not apps_only:
        print(__doc__)
        return 2
    apps_only = apps_only.rstrip("/") + "/"
    base = next((a.split("=", 1)[1] for a in argv if a.startswith("--webdriver=")), probe.WEBDRIVER).rstrip("/")
    caps = {"capabilities": {"alwaysMatch": {"browserName": "firefox",
                                             "moz:firefoxOptions": {"args": ["-headless"]}}}}
    sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

    fails = []
    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        time.sleep(25)
        urls = js("return performance.getEntriesByType('resource').map(e=>e.name)") or []
        own = [u for u in urls if u.startswith(url.rstrip("/") + "/") and "/sites" in u]
        theirs = [u for u in urls if u.startswith(apps_only) and "/sites" in u]
        print(f"  site requests: this domain {len(own)}, the apps-only origin {len(theirs)}")
        for u in theirs[:5]:
            print("   ", u)
        if not own:
            fails.append("this domain's own sites were not fetched either, so the window measured nothing")
        if theirs:
            fails.append(f"the apps-only origin was asked for its sites {len(theirs)} time(s)")
        js(probe.OPEN_WINDOW, ["+ apps"])
        time.sleep(12)
        sels = js(SR + "return [...sr.querySelectorAll('[data-control=\"details\"][data-selection]')]"
                       ".map(e=>e.getAttribute('data-selection'))") or []
        fetched = js("return performance.getEntriesByType('resource').map(e=>e.name)") or []
        peers = {u[len(apps_only):].split("/", 1)[0] for u in fetched if u.startswith(apps_only)}
        listed = [s for s in sels if s.rsplit("@", 1)[-1] in peers]
        print(f"  My apps: {len(sels)} cards, {len(listed)} from the apps-only publisher")
        if not listed:
            fails.append("My apps carries nothing from the apps-only publisher")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")
    for f in fails:
        print("  ✗", f)
    print("APPS-ONLY:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
