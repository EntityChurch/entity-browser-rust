#!/usr/bin/env python3
"""Install one app, keep it across a reload, uninstall it (B-81, §2.5).

    python3 tools/e2e/apps-sweep/install_check.py http://host:8620/ [--webdriver=http://localhost:4481]
        [--app=radio]

In ONE fresh profile on a preview where `--app` comes from ANOTHER publisher
(`make preview SCENARIO=curated`: radio is media's):

1. Its details view reads *not installed* and, once the publisher's signature
   is fetched and checks out (R13), offers Install.
2. Install → *installed* (`current`), with Uninstall and the sentence that
   says what it keeps.
3. A reload keeps it installed.
4. Uninstall → *not installed* again.

Exit 0 when every step holds.
"""
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
SHELL = "const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"
STATE = SR + ("const b=sr.querySelector('[data-field=\"apps-install\"]');if(!b)return null;"
              "return {standing:b.getAttribute('data-standing'),take:!!b.querySelector('[data-control=\"take\"]'),"
              "uninstall:!!b.querySelector('[data-control=\"uninstall\"]'),text:b.textContent}")


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = lambda k, d: next((a.split("=", 1)[1] for a in argv if a.startswith(f"--{k}=")), d)  # noqa: E731
    base = opt("webdriver", probe.WEBDRIVER).rstrip("/")
    app = opt("app", "radio")
    url = url.split("?")[0].rstrip("/") + "/"
    caps = {"capabilities": {"alwaysMatch": {"browserName": "firefox",
            "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]}}}}

    def poll(fn, budget, every=0.5):
        t0 = time.time()
        while time.time() - t0 < budget:
            v = fn()
            if v:
                return v
            time.sleep(every)
        return None

    sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

    def details():
        js(probe.OPEN_WINDOW, ["+ apps"])
        poll(lambda: js(SR + "return sr.querySelectorAll('.app-card').length"), 40)
        ok = poll(lambda: js(SR + "const d=[...sr.querySelectorAll('[data-control=\"details\"]')].find(b=>(b.getAttribute('data-selection')||'').includes('/'+arguments[0]+'@'));if(d){d.click();return true}return false", [app]), 30)
        return ok and poll(lambda: js(STATE), 20)

    def press(control):
        js(SR + "const b=sr.querySelector('[data-field=\"apps-install\"] [data-control=\"'+arguments[0]+'\"]');if(b)b.click();", [control])

    fails = []
    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        poll(lambda: js(SHELL), 40)
        st = details()
        print(f"  1. {app} details: {st}")
        if not st or st["standing"] != "not-installed":
            fails.append(f"a fresh profile should read not-installed: {st}")
        st = poll(lambda: (lambda s: s if s and s["take"] else None)(js(STATE)), 30) or js(STATE)
        print(f"     after the signature fetch: take={st and st['take']} ({st and st['text']!r})")
        if not st or not st["take"]:
            fails.append("Install was never offered — the signature did not arrive or did not verify (R13)")
        else:
            press("take")
            st = poll(lambda: (lambda s: s if s and s["standing"] == "current" else None)(js(STATE)), 15) or js(STATE)
            print(f"  2. after Install: {st}")
            if not st or st["standing"] != "current" or not st["uninstall"]:
                fails.append(f"Install did not make it installed: {st}")
            time.sleep(3)
            probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
            poll(lambda: js(SHELL), 40)
            time.sleep(3)
            st = js(STATE) or details()
            print(f"  3. after a reload: {st}")
            if not st or st["standing"] != "current":
                fails.append(f"the install did not survive a reload: {st}")
            press("uninstall")
            st = poll(lambda: (lambda s: s if s and s["standing"] == "not-installed" else None)(js(STATE)), 15) or js(STATE)
            print(f"  4. after Uninstall: {st}")
            if not st or st["standing"] != "not-installed":
                fails.append(f"Uninstall did not make it not-installed: {st}")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")

    for f in fails:
        print("  ✗", f)
    print("INSTALL:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
