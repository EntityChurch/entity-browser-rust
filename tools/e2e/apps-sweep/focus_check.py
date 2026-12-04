#!/usr/bin/env python3
"""Focusing a window from the window list puts THAT window on screen (2026-11-12).

    python3 tools/e2e/apps-sweep/focus_check.py http://host:8620/ [--webdriver=http://localhost:4481]

Opens four windows in the default (stack) layout, then presses the window
list's entry for the bottom one. Holds when:

1. every `[data-instance=N]` lookup the shell makes has the window itself
   among its matches (a diagnostic line: the list row and the taskbar carry
   the id too, which is what broke it);
2. after the press, the bottom window's top edge is inside the viewport.

Falsified on `78cd37f2`: the row matched first, and the window stayed at
y=4116 in an 814px viewport.
"""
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
    caps = {"capabilities": {"alwaysMatch": {"browserName": "firefox",
            "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "900"]}}}}
    sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

    fails = []
    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url.split("?")[0]})
        t0 = time.time()
        while not js(SHELL) and time.time() - t0 < 40:
            time.sleep(0.5)
        for w in ["file manager", "feed", "chat", "+ apps"]:
            js(probe.OPEN_WINDOW, [w])
            time.sleep(3)
        hits = js(SR + "return [...sr.querySelectorAll('section.window')].map(s=>{const id=s.getAttribute('data-instance');"
                       "return [id,[...sr.querySelectorAll(\"[data-instance='\"+id+\"']\")].map(e=>e.tagName.toLowerCase()).join('|')]})")
        print(f"  1. windows and what their id matches: {hits}")
        if not hits or len(hits) < 3:
            fails.append(f"expected several windows open, got {hits}")
        js(SR + "const ws=[...sr.querySelectorAll('section.window')];const id=ws[ws.length-1].getAttribute('data-instance');window.__id=id;"
                "const t=sr.querySelector(\".active-entry[data-instance='\"+id+\"'] .active-title\");window.__had=!!t;if(t)t.click();")
        time.sleep(1.5)
        got = js(SR + "const w=sr.querySelector(\"section.window[data-instance='\"+window.__id+\"']\");const r=w.getBoundingClientRect();"
                      "return {id:window.__id,entry:window.__had,top:Math.round(r.top),viewport:innerHeight}")
        print(f"  2. after pressing the bottom window's list entry: {got}")
        if not got["entry"]:
            fails.append("the window list has no entry for the bottom window")
        elif not (0 <= got["top"] < got["viewport"]):
            fails.append(f"the window was not brought on screen: top {got['top']} in a {got['viewport']}px viewport")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")
    for f in fails:
        print("  ✗", f)
    print("FOCUS:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
