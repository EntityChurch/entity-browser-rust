#!/usr/bin/env python3
"""Score this host's `x-fs` with entity-apps' own **Files check** app.

Files check (`apps/files-check/`) runs ~90 cases of their `HOST-FILES.md` on the
wire and reports each as P / W / F / S — **S counts against the verdict**. It is
the contract's instrument, not ours, which is why it is the gate for `B-56`.

It is driven the way a person takes its steps: press a step inside the app's
frame, then answer OUR picker (drawn over the app, outside the frame), and
repeat. Step 5 (*Open with*) is not built on this host (`B-57`) and is left
unrun — it reports S, honestly. Step 6 (*a second visit*) closes the app and
opens it again.

    make e2e-grid GRID_PORT=4481
    make serve DIST=dist-appcheck PORT=8093      # a deployment carrying files-check
    python3 tools/e2e/apps-sweep/fs_check.py http://localhost:8093/

Exit 0 when the report's verdict has no F; the whole report is printed.
"""
import re
import sys
import time

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import probe  # noqa: E402  (the WebDriver helpers and the shell's selectors)

APP = "files check"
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

    def into_frame():
        el = js(probe.FRAME_EL)
        ref = list(el.values())[0] if isinstance(el, dict) else None
        probe.wd("POST", f"{base}/session/{sid}/frame", {"id": {probe.ELEMENT_KEY: ref}})

    def out_of_frame():
        probe.wd("POST", f"{base}/session/{sid}/frame/parent", {})

    def poll(fn, budget, every=0.5):
        t0 = time.time()
        while time.time() - t0 < budget:
            v = fn()
            if v:
                return v
            time.sleep(every)
        return None

    def launch():
        names = js(probe.CARDS) or []
        idx = next((i for i, n in enumerate(names) if APP in n.lower()), None)
        if idx is None:
            print(f"!! no {APP!r} card among {len(names)}: {names[:8]}")
            return False
        js(probe.CLICK_CARD, [idx])
        if not poll(lambda: (js(probe.FRAME) or {}).get("found"), 30):
            print("!! the app's frame never appeared")
            return False
        into_frame()
        ok = poll(lambda: js("return document.querySelectorAll('li.fc-step').length"), 30)
        lede = js("const l=document.querySelector('.entity-panel p, .fc-lede');return l?l.textContent:''")
        print(f"  files check is up: {ok} step rows. lede: {lede!r}")
        out_of_frame()
        return bool(ok)

    def picker_up():
        return js(SR + "const p=sr.querySelector('[data-field=\"app-fs-picker\"]');return !!p && !p.hasAttribute('hidden');")

    def click(sel):
        return js(SR + "const e=sr.querySelector(arguments[0]);if(!e||e.hasAttribute('hidden'))return false;e.click();return true;", [sel])

    def enter_a_folder():
        if not click('[data-fs-row="folder"]'):
            click('[data-field="app-fs-new-folder"]')  # a fresh profile has none
        return poll(lambda: js(SR + "const u=sr.querySelector('[data-field=\"app-fs-up\"]');return !!u && !u.hasAttribute('hidden');"), 15)

    def press_step(i):
        into_frame()
        ok = js("const b=document.querySelectorAll('li.fc-step')[arguments[0]];const g=b&&b.querySelector('button.fc-go');"
                "if(!g||g.disabled)return false;g.click();return true;", [i])
        out_of_frame()
        return ok

    def step_note(i):
        into_frame()
        n = js("const b=document.querySelectorAll('li.fc-step')[arguments[0]];return b?(b.querySelector('.fc-step-note')||{}).textContent||'':''", [i])
        out_of_frame()
        return n

    STEPS = [
        ("folder", lambda: enter_a_folder() and click('[data-field="app-fs-choose"]')),
        ("file", lambda: enter_a_folder() and click('[data-field="app-fs-save"]')),
        # §5: a save onto an existing name asks first — the first press arms
        # "Replace", the second confirms.
        ("replace", lambda: enter_a_folder() and click('[data-field="app-fs-save"]')
         and poll(lambda: "Replace" in (js(SR + "return (sr.querySelector('[data-field=\"app-fs-save\"]')||{}).textContent||''") or ""), 5)
         and click('[data-field="app-fs-save"]')),
        ("cancel", lambda: click('[data-field="app-fs-cancel"]')),
    ]

    try:
        probe.wd("POST", f"{base}/session/{sid}/url", {"url": url})
        if not poll(lambda: js("const h=document.getElementById('dom-layer');return !!(h&&h.shadowRoot&&h.shadowRoot.querySelector('.command-palette'))"), 30):
            print("!! the shell never drew")
            return 1
        print(js(probe.OPEN_WINDOW, ["apps"]))
        time.sleep(4)
        if not launch():
            return 1
        for i, (key, answer) in enumerate(STEPS):
            pressed = press_step(i)
            up = poll(picker_up, 15) if pressed else None
            answered = bool(up) and bool(answer())
            closed = poll(lambda: not picker_up(), 15)
            time.sleep(2)
            print(f"  step {i + 1} {key}: pressed={pressed} picker={bool(up)} answered={answered} closed={bool(closed)} note={step_note(i)!r}")
        # Step 6: a second visit — close the app and open it again.
        js(SR + "const b=sr.querySelector('.gm-back');if(b)b.click();return !!b;")
        time.sleep(3)
        print("  step 6 reopen:")
        launch()
        time.sleep(4)
        into_frame()
        js("const b=[...document.querySelectorAll('button.fc-tool')][0];if(b)b.click();return !!b;")
        time.sleep(1)
        report = js("const r=document.querySelector('textarea.fc-report');return r?r.value:''") or ""
        out_of_frame()
        print("\n── Files check's report ──────────────────────────────")
        print(report)
        m = re.search(r"(\d+)\s*P\D+(\d+)\s*W\D+(\d+)\s*F\D+(\d+)\s*S", report)
        if m:
            p, w, f, s = map(int, m.groups())
            print(f"\nTALLY: {p} P · {w} W · {f} F · {s} S")
            return 0 if f == 0 else 1
        print("\n!! no tally found in the report")
        return 1
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")


if __name__ == "__main__":
    sys.exit(main(sys.argv))
