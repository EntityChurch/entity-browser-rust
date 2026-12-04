#!/usr/bin/env python3
"""Score this host's `x-fs` with entity-apps' own **Files check** app.

Files check (`apps/files-check/`) runs ~90 cases of their `HOST-FILES.md` on the
wire and reports each as P / W / F / S — **S counts against the verdict**. It is
the contract's instrument, not ours, which is why it is the gate for `B-56`.

It is driven the way a person takes its steps: press a step inside the app's
frame, then answer OUR picker (drawn over the app, outside the frame), and
repeat. Step 5 (*Open with*) is taken from the host's Files window while the
app runs (HOST-FILES §8, B-132). Step 6 (*a second visit*) closes the app and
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

    host_fails = []  # what the host's own surface got wrong, beside the app's tally

    def enter_a_folder():
        if not click('[data-fs-row="folder"]'):
            # A fresh profile has none: New folder asks for a NAME (operator,
            # 2026-11-12), and the folder made must carry it.
            click('[data-field="app-fs-new-folder"]')
            js(SR + "const i=sr.querySelector('[data-field=\"app-fs-new-folder-name\"]');if(i&&!i.hasAttribute('hidden')){i.value='Named by fs_check';i.dispatchEvent(new Event('input'));}")
            click('[data-field="app-fs-new-folder-create"]')
            named = poll(lambda: js(SR + "const p=sr.querySelector('[data-field=\"app-fs-place\"]');return p&&p.textContent.includes('Named by fs_check')"), 10)
            if not named:
                host_fails.append("New folder did not make a folder under the name typed")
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

    def at_my_files_top(kind):
        """The picker opens IN My files with the control this pick needs already
        showing — no row to click first (B-132: the top used to hide the name
        field and Save, and a fresh profile had no root to click into)."""
        want = {"save": ["app-fs-name", "app-fs-save"], "folder": ["app-fs-choose"]}[kind]
        # And what it does NOT need is not DRAWN — measured by layout, not by the
        # attribute: the name field carried `hidden` while an inline
        # `display:block` drew it in every folder and open pick (2026-11-12).
        hide = {"save": ["app-fs-choose"], "folder": ["app-fs-name", "app-fs-save"]}[kind]
        return poll(lambda: js(SR + "const drawn=f=>{const e=sr.querySelector('[data-field=\"'+f+'\"]');"
                                    "return !!e && e.getClientRects().length>0;};"
                                    "return arguments[0].every(drawn) && !arguments[1].some(drawn);", [want, hide]), 15)

    STEPS = [
        ("folder", lambda: at_my_files_top("folder") and click('[data-field="app-fs-choose"]')),
        ("file", lambda: at_my_files_top("save") and click('[data-field="app-fs-save"]')),
        # §5: a save onto an existing name asks first — the first press arms
        # "Replace", the second confirms.
        ("replace", lambda: at_my_files_top("save") and click('[data-field="app-fs-save"]')
         and poll(lambda: "Replace" in (js(SR + "return (sr.querySelector('[data-field=\"app-fs-save\"]')||{}).textContent||''") or ""), 5)
         and click('[data-field="app-fs-save"]')),
        ("cancel", lambda: click('[data-field="app-fs-cancel"]')),
    ]
    _ = enter_a_folder  # kept for a step that must go one level down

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
        # Step 5: Open with (§8) — from the HOST's Files window, while the app
        # runs: the test file step 2 saved, *Open with…*, Files check. The
        # running app is handed it as `x-fs-open`; nothing new opens.
        print("  step 5 open with:", js(probe.OPEN_WINDOW, ["file manager"]))
        row = poll(lambda: js(SR + "const r=[...sr.querySelectorAll('[data-field=\"files-row\"]')]"
                                   ".find(r=>(r.getAttribute('data-file-name')||'').endsWith('.fscheck'));"
                                   "if(!r)return false;const b=r.querySelector('[data-field=\"files-open-with\"]');"
                                   "if(!b)return 'no Open with on the row';b.click();return true;"), 20)
        presses = []

        def press_choice():
            # Pressed again only while the list is still up — and COUNTED, so a
            # list a person must press twice reads as that, not as a pass.
            got = js(SR + "const f=sr.querySelector('[data-form=\"open-with\"]');if(!f)return 'closed';"
                          "const b=[...f.querySelectorAll('[data-field=\"files-open-with-app\"]')]"
                          ".find(b=>(b.getAttribute('data-app')||'').includes('files-check'));"
                          "if(!b)return false;b.click();return 'pressed';")
            if got == "pressed":
                presses.append(time.time())
                time.sleep(1.5)
            return got == "closed" and bool(presses)
        chose = f"{poll(press_choice, 40, every=0.2)} after {len(presses)} press(es)"
        note = poll(lambda: (lambda n: n if n and n != 'Make the test file first.' else None)(step_note(4)), 15)
        choices = js(SR + "return [...sr.querySelectorAll('[data-field=\"files-open-with-app\"]')].map(b=>b.textContent)")
        notice = js(SR + "const n=sr.querySelector('[data-field=\"files-notice\"]');return n?n.textContent:''")
        print(f"  step 5 open with: row={row} chose={chose} note={note!r} (choices still drawn: {choices}; notice: {notice!r})")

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
        # Step 5b: Open with when the app is NOT running (§8): close it, open the
        # file with it again from Files — a new Apps window launches it, with
        # the file in `init['x-fs'].open`.
        js(SR + "const b=sr.querySelector('.gm-back');if(b)b.click();return !!b;")
        time.sleep(3)
        js(probe.OPEN_WINDOW, ["file manager"])
        row = poll(lambda: js(SR + "const r=[...sr.querySelectorAll('[data-field=\"files-row\"]')]"
                                   ".find(r=>(r.getAttribute('data-file-name')||'').endsWith('.fscheck'));"
                                   "if(!r)return false;const b=r.querySelector('[data-field=\"files-open-with\"]');"
                                   "if(!b)return false;b.click();return true;"), 20)
        presses.clear()
        chose = poll(press_choice, 40, every=0.2)
        framed = poll(lambda: (js(probe.FRAME) or {}).get("found"), 30)
        how = None
        if framed:
            time.sleep(4)
            into_frame()
            js("const b=[...document.querySelectorAll('button.fc-tool')][0];if(b)b.click();return !!b;")
            time.sleep(1)
            again = js("const r=document.querySelector('textarea.fc-report');return r?r.value:''") or ""
            out_of_frame()
            lines = again.splitlines()
            at = next((i for i, l in enumerate(lines) if "open.how" in l), None)
            how = " / ".join(lines[at:at + 3]) if at is not None else None
        launched = bool(how and "at launch" in how)
        print(f"  step 5b open with, not running: row={row} chose={chose} presses={len(presses)} app framed={bool(framed)} -> {how!r}")
        m = re.search(r"(\d+)\s*P\D+(\d+)\s*W\D+(\d+)\s*F\D+(\d+)\s*S", report)
        if m:
            p, w, f, s = map(int, m.groups())
            print(f"\nTALLY: {p} P · {w} W · {f} F · {s} S" + ("" if launched else "  + step 5b FAILED (not handed over at launch)"))
            for hf in host_fails:
                print("  ✗ host:", hf)
            return 0 if f == 0 and launched and not host_fails else 1
        print("\n!! no tally found in the report")
        return 1
    finally:
        probe.wd("DELETE", f"{base}/session/{sid}")


if __name__ == "__main__":
    sys.exit(main(sys.argv))
