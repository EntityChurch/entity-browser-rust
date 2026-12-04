#!/usr/bin/env python3
"""*Search the registry* finds apps the person's list does not carry, and adds
nothing until one is opened (B-257 chunk 3).

On `make preview SCENARIO=curated`, the list is landing + media and `games` is
only a name in the registry. Five checks:

1. the registry scope lists cards from publishers NOT on the person's list
   (games' apps), read by the walk with nothing looked up by hand;
2. its counts agree with what it shows (AP83): the walk's *publishers with
   apps* equals the number of publishers among the cards;
3. going back, My apps is exactly what it was — looking added nothing (B-79);
4. after a reload the scope shows the same cards at once, off the cached walk;
5. opening one card from the scope grows My apps by exactly one.

    python3 tools/e2e/apps-sweep/registry_check.py http://host:8600/ [--webdriver=http://localhost:4466]

Exit 0 when all hold.
"""
import re
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    base = next((a.split("=", 1)[1] for a in argv if a.startswith("--webdriver=")), probe.WEBDRIVER).rstrip("/")
    caps = {"capabilities": {"alwaysMatch": {
        "browserName": "firefox",
        "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]},
    }}}
    sid = probe.wd("POST", f"{base}/session", caps)["value"]["sessionId"]

    def js(src, args=None):
        return probe.wd("POST", f"{base}/session/{sid}/execute/sync", {"script": src, "args": args or []})["value"]

    def poll(fn, budget, every=0.5):
        t0 = time.time()
        while time.time() - t0 < budget:
            v = fn()
            if v:
                return v
            time.sleep(every)
        return None

    def load():
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        ok = poll(lambda: js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"), 30)
        time.sleep(5)
        return ok

    def settled_cards(budget=60):
        """The card selections once the same set is seen twice, 3 s apart."""
        last, cur = None, []
        t0 = time.time()
        while time.time() - t0 < budget:
            time.sleep(3)
            cur = js(SR + "return [...sr.querySelectorAll('[data-control=\"details\"][data-selection]')].map(e=>e.getAttribute('data-selection'))") or []
            reading = js(SR + "return [...sr.querySelectorAll('*')].some(e=>e.childElementCount===0&&/Reading the registry/.test(e.textContent))")
            if cur == last and cur and not reading:
                break
            last = cur
        return cur

    def own_list():
        js(SR + "sr.querySelectorAll('.window header .close').forEach(x=>x.click());")
        time.sleep(1)
        js(probe.OPEN_WINDOW, ["+ apps"])
        return settled_cards()

    def registry_scope():
        """Enter the scope from My apps, which the window is on."""
        if not poll(lambda: js(SR + "const b=sr.querySelector('[data-control=\"registry\"]');if(!b)return false;b.click();return true;"), 20):
            return None, None
        if not poll(lambda: js(SR + "return [...sr.querySelectorAll('*')].some(e=>e.childElementCount===0&&/Apps from publishers in/.test(e.textContent))"), 20):
            return None, None
        cards = settled_cards(90)
        line = js(SR + "const e=[...sr.querySelectorAll('*')].find(e=>e.childElementCount===0&&/Names read:/.test(e.textContent));return e?e.textContent:''")
        return cards, line

    def publishers(sels):
        return {s.rsplit("@", 1)[-1] for s in sels if "@" in s}

    fails = []
    try:
        if not load():
            print("!! the shell never drew")
            return 1
        mine = own_list()
        print(f"  My apps: {len(mine)} cards from {len(publishers(mine))} publishers")

        # 1 + 2
        found, line = registry_scope()
        if found is None:
            fails.append("no Search the registry control, or the scope never drew its title")
            found, line = [], ""
        extra = sorted(set(found) - set(mine))
        print(f"  registry scope: {len(found)} cards; {line!r}")
        print(f"  not on My apps: {extra}")
        if not extra:
            fails.append("the registry scope found nothing the person's list does not already carry")
        # Numbers arrive bidi-isolated (U+2068 … U+2069), as every `t()` arg does.
        m = re.search(r"publishers with apps: (\d+)", re.sub("[\u2066-\u2069]", "", line or ""))
        if not m:
            fails.append(f"the walk line says no publisher count: {line!r}")
        elif int(m.group(1)) != len(publishers(found)):
            fails.append(f"the walk counts {m.group(1)} publishers with apps, the grid shows {len(publishers(found))}")

        # 3
        js(SR + "const b=[...sr.querySelectorAll('button')].find(b=>/My apps/.test(b.textContent));if(b)b.click();")
        back = settled_cards()
        print(f"  back on My apps: {len(back)} cards")
        if sorted(back) != sorted(mine):
            fails.append(f"looking at the registry changed My apps: {len(mine)} -> {len(back)}")

        # 4
        load()
        own_list()
        t0 = time.time()
        again, _ = registry_scope()
        print(f"  after a reload: {len(again or [])} cards in {time.time() - t0:.0f}s")
        if not again or not set(extra) <= set(again):
            fails.append("after a reload the registry scope did not show what it found before")

        # 5
        if extra:
            pick = extra[0]
            ok = js(SR + "const d=[...sr.querySelectorAll('[data-control=\"details\"]')].find(e=>e.getAttribute('data-selection')===arguments[0]);"
                         "if(!d)return false;const c=d.parentElement.parentElement.querySelector('button.app-card');if(!c)return false;c.click();return true;", [pick])
            print(f"  opened {pick}: {bool(ok)}")
            time.sleep(4)
            grown = own_list()
            print(f"  My apps after opening it: {len(grown)} cards")
            if sorted(grown) != sorted(mine + [pick]):
                fails.append(f"opening one app from the registry should add exactly it: {len(mine)} -> {len(grown)}")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")
    for f in fails:
        print("  ✗", f)
    print("REGISTRY:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
