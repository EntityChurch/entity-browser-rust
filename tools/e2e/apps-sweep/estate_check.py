#!/usr/bin/env python3
"""The Apps window's own list is every publisher the site carries — and stays so
after the person looks names up (B-133).

Measured 2026-11-12 on `make preview SCENARIO=federated-live`: a fresh profile's
Apps grid showed 59 cards (landing 54 + games 3 + media 2). Resolving
`media.example` in the Registry Browser and pressing *Open* re-marked the
deployment's route to media as *a name you looked up*, and the grid dropped to
57 — for good, since a deployment never overwrites a person's row. Media's apps
were then reachable only through *by publisher*.

Two checks, AP83 (COUNTS and SHOWS must agree):

1. the grid's card count equals the sum of *Here: N* over every publisher the
   sources view lists as this profile's (`mine` + `deployment`);
2. after every name in the registry is looked up and opened, (1) still holds
   and the count did not move;
3. where a name's publisher is NOT in the list (`make preview SCENARIO=curated`:
   `games`), browsing it offers *Add to my apps*; pressing it grows the list by
   exactly that publisher's apps, which survives a reload, and *Remove* takes
   them out again. Skipped — and said so — when every publisher is the site's.
4. (`B-257`) where a name's publisher is NOT in the list, OPENING one of its
   apps from the browse puts exactly that app in the person's list — the
   sources view counts it as *you opened* so (1) still holds — it survives a
   reload, and *Remove from My apps* on its details takes it out again.

    python3 tools/e2e/apps-sweep/estate_check.py http://host:8600/ [--webdriver=http://localhost:4481] [--viewer="Site Browser"]

Exit 0 when both hold.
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
    viewer = next((a.split("=", 1)[1] for a in argv if a.startswith("--viewer=")), "Site Browser")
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

    def close_all():
        js(SR + "sr.querySelectorAll('.window header .close').forEach(x=>x.click());")

    def estate():
        """(cards, held-by-mine+deployment, routes) for ONE fresh Apps window."""
        close_all()
        time.sleep(1)
        js(probe.OPEN_WINDOW, ["+ apps"])
        # Settled: the same count twice, 3 s apart — catalogs stream in.
        last, cards = -1, None
        for _ in range(15):
            time.sleep(3)
            cards = js(SR + "return sr.querySelectorAll('.app-card').length")
            if cards == last and cards:
                break
            last = cards
        js(SR + "const b=[...sr.querySelectorAll('[data-control=\"sources\"]')].pop();if(b)b.click();")
        rows = poll(lambda: js(SR + "return [...sr.querySelectorAll('[data-route]')].map(e=>{const tr=e.closest('tr');"
                                    "const r=tr.querySelector('[data-ran]');"
                                    "return [e.getAttribute('data-route'),"
                                    "tr.textContent.replace(/\\s+/g,' ').trim(),"
                                    "r?parseInt(r.getAttribute('data-ran'),10):0]})"), 15) or []
        held, routes = 0, []
        for route, text, ran in rows:
            # The held count is the "Here: N" span; a ran span follows it.
            m = re.findall(r"\d+", text.split("Browse")[0])
            n = int(m[-2] if ran and len(m) >= 2 else (m[-1] if m else 0))
            routes.append(f"{route}:{n}" + (f"+ran{ran}" if ran else ""))
            if route in ("mine", "deployment", "added"):
                held += n
            # `B-257`: apps of theirs on the list because the person opened them.
            held += ran
        return cards, held, routes

    fails = []
    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        if not poll(lambda: js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"), 30):
            print("!! the shell never drew")
            return 1
        time.sleep(5)
        before = estate()
        print(f"  fresh profile: {before[0]} cards; my publishers hold {before[1]}; {before[2]}")
        if before[0] != before[1]:
            fails.append(f"fresh: the grid shows {before[0]} but the publishers it lists hold {before[1]}")
        if not before[0]:
            fails.append("fresh: no cards at all")

        close_all()
        js(probe.OPEN_WINDOW, ["registry"])
        time.sleep(3)
        js(SR + "const b=sr.querySelector('[data-field=\"registry-browse\"]');if(b)b.click();")
        names = poll(lambda: js(SR + "return [...sr.querySelectorAll('[data-field=\"registry-resolve\"]')].map(e=>e.getAttribute('data-name'))"), 40) or []
        print(f"  registry names: {names}")
        if not names:
            fails.append("the registry listed no names, so step 2 measured nothing")
        for name in names:
            js(SR + "const b=[...sr.querySelectorAll('[data-field=\"registry-resolve\"]')].find(e=>e.getAttribute('data-name')===arguments[0]);if(b)b.click();", [name])
            got = poll(lambda: js(SR + "const all=[...sr.querySelectorAll('[data-field=\"registry-open\"]')];"
                                       "const b=all.find(e=>e.getAttribute('data-viewer')===arguments[0])||all[0];"
                                       "const c=sr.querySelector('[data-field=\"registry-resolve-card\"]');"
                                       "if(!b||!c||!c.textContent.includes(arguments[1]))return false;b.click();return b.getAttribute('data-viewer');", [viewer, name]), 40)
            print(f"  looked up {name}, opened in: {got}")
            time.sleep(3)

        after = estate()
        print(f"  after the lookups: {after[0]} cards; my publishers hold {after[1]}; {after[2]}")
        if after[0] != after[1]:
            fails.append(f"after: the grid shows {after[0]} but the publishers it lists hold {after[1]}")
        if after[0] != before[0]:
            fails.append(f"looking names up changed the person's list: {before[0]} -> {after[0]} cards")

        # 3. Add a publisher the site does not carry, from its browse view.
        added_name = None
        for name in names:
            close_all()
            js(probe.OPEN_WINDOW, ["registry"])
            time.sleep(2)
            js(SR + "const b=sr.querySelector('[data-field=\"registry-browse\"]');if(b)b.click();")
            poll(lambda: js(SR + "return sr.querySelectorAll('[data-field=\"registry-resolve\"]').length"), 30)
            js(SR + "const b=[...sr.querySelectorAll('[data-field=\"registry-resolve\"]')].find(e=>e.getAttribute('data-name')===arguments[0]);if(b)b.click();", [name])
            opened = poll(lambda: js(SR + "const b=sr.querySelector('[data-field=\"registry-open\"][data-viewer=\"Apps\"]');"
                                          "const c=sr.querySelector('[data-field=\"registry-resolve-card\"]');"
                                          "if(!b||!c||!c.textContent.includes(arguments[0]))return false;b.click();return true;", [name]), 30)
            if not opened:
                continue
            ctl = poll(lambda: js(SR + "const b=sr.querySelector('[data-field=\"apps-list-control\"][data-added=\"false\"]');"
                                       "if(!b)return false;b.click();return true;"), 15)
            if ctl:
                added_name = name
                break
        if not added_name:
            print("  step 3 skipped: every publisher in the registry is already the site's (no Add to offer)")
        else:
            time.sleep(3)
            # The browse view now offers Remove — the same fact, the other verb.
            flipped = poll(lambda: js(SR + "return !!sr.querySelector('[data-field=\"apps-list-control\"][data-added=\"true\"]')"), 15)
            grown = estate()
            print(f"  added {added_name}: {grown[0]} cards; my publishers hold {grown[1]}; {grown[2]} (Remove offered: {bool(flipped)})")
            if not flipped:
                fails.append("after Add, the browse view did not offer Remove")
            if not any(r.startswith("added:") for r in grown[2]):
                fails.append(f"no 'added' row in where-your-apps-come-from: {grown[2]}")
            added_held = sum(int(r.split(":")[1]) for r in grown[2] if r.startswith("added:"))
            if grown[0] != after[0] + added_held or not added_held:
                fails.append(f"Add grew the list {after[0]} -> {grown[0]}, but the added publisher holds {added_held}")
            if grown[0] != grown[1]:
                fails.append(f"added: the grid shows {grown[0]} but my publishers hold {grown[1]}")
            probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
            poll(lambda: js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"), 30)
            time.sleep(5)
            again = estate()
            print(f"  after a reload: {again[0]} cards; {again[2]}")
            if again[0] != grown[0]:
                fails.append(f"the added publisher did not survive a reload: {grown[0]} -> {again[0]}")
            # Remove, from where-your-apps-come-from (the panel is up after estate()).
            js(SR + "const b=sr.querySelector('[data-route=\"added\"]');const r=b&&b.closest('tr');"
                    "const x=r&&r.querySelector('[data-field=\"apps-list-control\"]');if(x)x.click();")
            time.sleep(3)
            gone = estate()
            print(f"  after Remove: {gone[0]} cards; {gone[2]}")
            if gone[0] != after[0]:
                fails.append(f"Remove did not take the list back: {again[0]} -> {gone[0]}, expected {after[0]}")

        # 4. (`B-257`) Open an app of a publisher the person never added.
        ran_name, sel = None, None
        for name in names:
            close_all()
            js(probe.OPEN_WINDOW, ["registry"])
            time.sleep(2)
            js(SR + "const b=sr.querySelector('[data-field=\"registry-browse\"]');if(b)b.click();")
            poll(lambda: js(SR + "return sr.querySelectorAll('[data-field=\"registry-resolve\"]').length"), 30)
            js(SR + "const b=[...sr.querySelectorAll('[data-field=\"registry-resolve\"]')].find(e=>e.getAttribute('data-name')===arguments[0]);if(b)b.click();", [name])
            opened = poll(lambda: js(SR + "const b=sr.querySelector('[data-field=\"registry-open\"][data-viewer=\"Apps\"]');"
                                          "const c=sr.querySelector('[data-field=\"registry-resolve-card\"]');"
                                          "if(!b||!c||!c.textContent.includes(arguments[0]))return false;b.click();return true;", [name]), 30)
            if not opened:
                continue
            # Only a publisher NOT on the list (its browse offers Add).
            if not poll(lambda: js(SR + "return !!sr.querySelector('[data-field=\"apps-list-control\"][data-added=\"false\"]')"), 15):
                continue
            sel = poll(lambda: js(SR + "const d=sr.querySelector('[data-control=\"details\"][data-selection]');"
                                       "if(!d)return false;const card=d.parentElement.parentElement.querySelector('button.app-card');"
                                       "if(!card)return false;card.click();return d.getAttribute('data-selection');"), 30)
            if sel:
                ran_name = name
                break
        if not ran_name:
            print("  step 4 skipped: every publisher in the registry is already on the list (nothing to open from outside it)")
        else:
            print(f"  opened {sel} from {ran_name}'s browse")
            time.sleep(4)
            with_ran = estate()
            print(f"  after opening it: {with_ran[0]} cards; my publishers hold {with_ran[1]}; {with_ran[2]}")
            if with_ran[0] != after[0] + 1:
                fails.append(f"opening one app of an un-added publisher grew the list {after[0]} -> {with_ran[0]}, expected +1")
            if with_ran[0] != with_ran[1]:
                fails.append(f"ran: the grid shows {with_ran[0]} but the sources view accounts for {with_ran[1]}")
            if not any("+ran1" in r for r in with_ran[2]):
                fails.append(f"the sources view does not say one app is there because it was opened: {with_ran[2]}")
            probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
            poll(lambda: js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"), 30)
            time.sleep(5)
            kept = estate()
            print(f"  after a reload: {kept[0]} cards")
            if kept[0] != with_ran[0]:
                fails.append(f"the opened app did not survive a reload: {with_ran[0]} -> {kept[0]}")
            # Remove from My apps, from its details on the person's own list.
            close_all()
            time.sleep(1)
            js(probe.OPEN_WINDOW, ["+ apps"])
            got = poll(lambda: js(SR + "const d=[...sr.querySelectorAll('[data-control=\"details\"]')].find(e=>e.getAttribute('data-selection')===arguments[0]);"
                                       "if(!d)return false;d.click();return true;", [sel]), 30)
            removed = got and poll(lambda: js(SR + "const b=sr.querySelector('[data-control=\"remove-from-list\"]');if(!b)return false;b.click();return true;"), 20)
            if not removed:
                fails.append("the opened app's details offer no Remove from My apps")
            time.sleep(3)
            gone = estate()
            print(f"  after Remove from My apps: {gone[0]} cards; {gone[2]}")
            if gone[0] != after[0]:
                fails.append(f"Remove from My apps did not take the list back: {with_ran[0]} -> {gone[0]}, expected {after[0]}")
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")
    for f in fails:
        print("  ✗", f)
    print("ESTATE:", "PASS" if not fails else f"FAIL ({len(fails)})")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
