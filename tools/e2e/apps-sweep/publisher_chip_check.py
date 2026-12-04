#!/usr/bin/env python3
"""*By publisher* as a filter in the one Apps list (B-133; a select since B-257 U3).

    python3 tools/e2e/apps-sweep/publisher_chip_check.py http://host:8620/ [--webdriver=http://localhost:4481]

In a fresh profile on a preview whose list has two or more publishers
(`make preview SCENARIO=curated`):

1. The Publisher select is drawn, with "All publishers" first and one option
   per publisher; All's count is the number of cards.
2. Each publisher option narrows the grid to exactly its count.
3. The choice survives a reload; All gives every card back.

Exit 0 when every check holds.
"""
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
SHELL = "const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"
CHIPS = SR + ("const r=sr.querySelector('select[data-field=\"apps-publisher-filter\"]');if(!r)return null;"
              "return [...r.options].map(o=>({pub:o.value,text:o.textContent,pressed:String(o.selected)}))")
CARDS = SR + "return sr.querySelectorAll('.app-card').length"


def count_of(text):
    digits = "".join(ch if ch.isdigit() else " " for ch in text).split()
    return int(digits[-1]) if digits else None


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    base = next((a.split("=", 1)[1] for a in argv if a.startswith("--webdriver=")), probe.WEBDRIVER).rstrip("/")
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

    def click(pub):
        js(SR + "const r=sr.querySelector('select[data-field=\"apps-publisher-filter\"]');"
           "if(r){r.value=arguments[0];r.dispatchEvent(new Event('change',{bubbles:true}));}", [pub])
        time.sleep(1.5)

    fails = []
    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        poll(lambda: js(SHELL), 40)
        js(probe.OPEN_WINDOW, ["+ apps"])
        poll(lambda: js(CARDS), 40)
        time.sleep(4)  # every catalog in
        chips = poll(lambda: js(CHIPS), 20) or []
        total = js(CARDS)
        print(f"  1. row: {[(c['pub'][:8], c['text']) for c in chips]}; cards {total}")
        if len(chips) < 3:
            fails.append(f"expected All + two or more publishers, got {len(chips)} chip(s)")
        elif chips[0]["pub"] != "" or count_of(chips[0]["text"]) != total:
            fails.append(f"All first, counting every card: {chips[0]} vs {total} cards")
        for c in chips[1:]:
            click(c["pub"])
            got = js(CARDS)
            print(f"  2. {c['text']!r}: {got} card(s)")
            if got != count_of(c["text"]):
                fails.append(f"{c['text']!r} drew {got} cards")
        if len(chips) >= 2:
            last = chips[-1]
            time.sleep(4)  # the view state persists on a debounce
            probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
            poll(lambda: js(SHELL), 40)
            poll(lambda: js(CARDS), 40)
            time.sleep(4)
            after = js(CARDS)
            print(f"  3. after a reload: {after} card(s) (want {count_of(last['text'])})")
            if after != count_of(last["text"]):
                fails.append(f"the publisher choice did not survive a reload: {after}")
            click("")
            back = js(CARDS)
            print(f"     All: {back} card(s) (want {total})")
            if back != total:
                fails.append(f"All gave back {back}, not {total}")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")

    for f in fails:
        print("  ✗", f)
    print("PUBLISHER-CHIPS:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
