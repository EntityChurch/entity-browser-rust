#!/usr/bin/env python3
"""Drive the real desktop app (Tauri + B) through WebKitWebDriver, as a person would: open the
Repositories window on B, and either measure its layout with a long file open (`layout`) or press
**Build** on this repository and follow the build in the Builds window to its end (`build`), with a
screenshot at every change and a timeline of what the window said. `B-381`, 12-16 (j). Or (`grants`,
AUDIT-2026-12-17-a) a real BROWSER from a Selenium grid (`GRID=`) connects to B first, the desktop
gives it full access and takes it back, and the browser's Builds window is timed following both.

Started by `run.sh`, which owns the display, the driver and every process's bound; argv: PHASE BIN.
Writes into $OUT: shots/, timeline-PHASE.json, session-PHASE.txt (for a screenshot out of band).
"""
import json, os, sys, time
from selenium import webdriver
from selenium.webdriver.webkitgtk.options import Options

S = os.environ["OUT"]
SHOTS = f"{S}/shots"
os.makedirs(SHOTS, exist_ok=True)
BIN = sys.argv[2]
PHASE = sys.argv[1]
T0 = time.time()
TIMELINE = []


def log(what, **kw):
    row = {"t": round(time.time() - T0, 1), "what": what, **kw}
    TIMELINE.append(row)
    print(json.dumps(row, ensure_ascii=False), flush=True)


opts = Options()
opts.binary_location = BIN
opts.set_capability("browserName", "wry")  # wry's ApplicationInfo name; selenium's default is MiniBrowser
d = webdriver.Remote(command_executor=f"http://127.0.0.1:{os.environ['WD_PORT']}", options=opts)
open(f"{S}/session-{PHASE}.txt", "w").write(d.session_id)

ROOT = "const L=document.getElementById('dom-layer'); const R=L?(L.shadowRoot||L):document;"


def js(body, *args):
    return d.execute_script(ROOT + body, *args)


def shot(name):
    p = f"{SHOTS}/{PHASE}-{len(TIMELINE):03d}-{name}.png"
    d.save_screenshot(p)
    log("shot", file=p)


def wait(body, what, timeout=120, every=0.5, *args):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        last = js(body, *args)
        if last:
            return last
        time.sleep(every)
    log("TIMEOUT", waiting_for=what, last=last)
    shot("timeout-" + what.replace(" ", "_"))
    raise SystemExit(f"timeout: {what}")


def spawn(label):
    r = wait("""const want=arguments[0]; for (const b of R.querySelectorAll('button.spawn-btn')) {
                 if (b.textContent.trim().replace(/^\+\s*/,'')===want) { b.click(); return 'clicked'; } } return null;""",
             f"spawn {label}", 60, 0.5, label)
    log("spawned", window=label, r=r)
    time.sleep(1.5)


def pick(field, want_text_part):
    """Choose the option of the select data-field=field whose text contains want_text_part."""
    return js("""const [f,w]=arguments; const s=R.querySelector(`select[data-field="${f}"]`); if(!s) return 'no-select';
               for (const o of s.options) { if (o.text.includes(w)||o.value===w) { s.value=o.value;
                 s.dispatchEvent(new Event('change',{bubbles:true})); return 'picked '+o.text; } }
               return 'options: '+[...s.options].map(o=>o.text).join(' | ');""", field, want_text_part)


def selects(field):
    return js("""const s=R.querySelector(`select[data-field="${arguments[0]}"]`);
               return s?[...s.options].map(o=>[o.value,o.text]):null;""", field)


def text(sel):
    return js("const e=R.querySelector(arguments[0]); return e?e.innerText:null;", sel)


def rect(sel):
    return js("""const e=R.querySelector(arguments[0]); if(!e) return null; const r=e.getBoundingClientRect();
               return {top:Math.round(r.top),h:Math.round(r.height),w:Math.round(r.width),sh:e.scrollHeight};""", sel)


def both(browser, desktop, t0, when, timeout=120, every=0.1):
    """Seconds from `t0` until each of `browser` and `desktop` answers truthy, polled together."""
    seen = [None, None]
    end = time.time() + timeout
    while time.time() < end and None in seen:
        for i, probe in enumerate((browser, desktop)):
            if seen[i] is None and probe():
                seen[i] = round(time.time() - t0, 2)
        time.sleep(every)
    if None in seen:
        log("TIMEOUT", waiting_for=when, browser_s=seen[0], desktop_s=seen[1])
        shot("timeout-" + when.replace(" ", "_"))
        raise SystemExit(f"timeout: {when}")
    return seen


def grants():
    """AUDIT-2026-12-17-a, the operator's road: a BROWSER connects to B first, holding nothing; the
    desktop gives it full access; its Builds window must reach B with no reload. Then the desktop takes
    it back, and the browser's Builds must be refused again. Times each from the press."""
    from selenium.webdriver.firefox.options import Options as FxOptions
    b = webdriver.Remote(command_executor=os.environ["GRID"], options=FxOptions())
    try:
        b.set_window_size(1400, 900)

        def bjs(body, *args):
            return b.execute_script(ROOT + body, *args)

        def bshot(name):
            p = f"{SHOTS}/{PHASE}-{len(TIMELINE):03d}-browser-{name}.png"
            b.save_screenshot(p)
            log("shot", file=p)

        def bwait(body, what, timeout=120, every=0.5):
            end = time.time() + timeout
            last = None
            while time.time() < end:
                last = bjs(body)
                if last:
                    return last
                time.sleep(every)
            log("TIMEOUT", waiting_for=what, last=last)
            bshot("timeout-" + what.replace(" ", "_"))
            raise SystemExit(f"timeout: {what}")

        def bspawn(label):
            bwait("""for (const x of R.querySelectorAll('button.spawn-btn')) { if (x.textContent.trim().replace(/^\+\s*/,'')==='%s') { x.click(); return 1; } } return null;""" % label,
                  f"browser spawn {label}", 60)
            log("browser spawned", window=label)
            time.sleep(1.5)

        builds = """const h=R.querySelector('select[data-field="builds-host"]'); const r=R.querySelector('[data-field="builds-runner"]');
                    return {host: h ? h.options[h.selectedIndex].text : null, hosts: h ? [...h.options].map(o=>o.text) : null,
                            runner: r ? r.innerText.replace(/\s+/g,' ').trim() : null};"""

        b.get(f"http://127.0.0.1:{os.environ['APP_PORT']}/")
        bwait("return R.querySelector('button.spawn-btn')?1:null", "browser boot", 180)
        log("browser booted")
        # What a person does in the browser: Connections, Connect by address, B's address. The page the
        # app server serves is told B is its rendezvous, which is not a connection to B.
        bspawn("Connections")
        addr = f"ws://127.0.0.1:{os.environ['PEER_PORT']}"
        bwait("""const i=[...R.querySelectorAll('input')].find(x=>x.placeholder==='ws://192.168.1.10:4041'); if(!i) return null;
                 i.focus(); i.value='%s'; i.dispatchEvent(new Event('input',{bubbles:true})); return 1;""" % addr,
              "browser address field", 60)
        bwait("""for (const x of R.querySelectorAll('button')) { if (x.textContent.trim()==='Connect') { x.click(); return 1; } } return null;""",
              "browser Connect", 30)
        log("browser pressed Connect", addr=addr)
        time.sleep(4)
        bshot("connected")
        bspawn("Builds")
        time.sleep(4)
        log("browser builds BEFORE", **bjs(builds))
        bshot("builds-before")

        # The desktop: the browser's row in Connections, and its one button.
        spawn("Connections")
        give = wait("""for (const x of R.querySelectorAll('button[data-field$="full-access"]')) { return x.dataset.field; } return null;""",
                    "a full-access button for the browser", 180, 1)
        shot("connections-before")
        js("""const x=R.querySelector(`button[data-field="${arguments[0]}"]`); x.click(); return 1;""", give)
        t_give = time.time()
        log("desktop pressed Give full access", button=give)

        # What the window says, never a name: the browser has not named B, so it shows a short id.
        # ⭐ BOTH sides are watched from the press, together (12-17 (e)): the desktop's card was read only
        # after the browser's steps and their sleeps, so it could not read below ~5 s, and *the card took
        # 5 s* was the script's number, not the window's.
        reached = """const h=R.querySelector('select[data-field="builds-host"]'); const r=R.querySelector('[data-field="builds-runner"]');
                     const host=h?h.options[h.selectedIndex].text:''; const t=r?r.innerText:'';
                     return (host && host!=='This device' && /Offers a container runner/.test(t)) ? t : null;"""
        card = """const x=R.querySelector('button[data-field="full-access-take"]'); return x?1:null;"""
        seen = both(lambda: bjs(reached), lambda: js(card), t_give, "after the give")
        log("BROWSER BUILDS REACHED B", after_s=seen[0], **bjs(builds))
        log("DESKTOP CARD SHOWS FULL ACCESS", after_s=seen[1])
        bshot("builds-after-give")

        bspawn("Terminal")
        time.sleep(3)
        log("browser terminal", text=bjs("""const w=[...R.querySelectorAll('[data-field]')].find(e=>/terminal/i.test(e.dataset.field)); return w?w.innerText.slice(0,300):document.title;"""))
        bshot("terminal")

        shot("connections-held")
        js("R.querySelector('button[data-field=\"full-access-take\"]').click(); return 1;")
        t_take = time.time()
        log("desktop pressed Take back")
        refused = """const r=R.querySelector('[data-field="builds-runner"]'); const t=r?r.innerText:''; return /does not let this device/.test(t) ? t : null;"""
        gone = """return R.querySelector('button[data-field="full-access-take"]') ? null : 1;"""
        seen = both(lambda: bjs(refused), lambda: js(gone), t_take, "after the take-back")
        log("BROWSER BUILDS REFUSED", after_s=seen[0])
        log("DESKTOP CARD NO LONGER LISTS IT", after_s=seen[1])
        bshot("builds-after-take")
        shot("connections-after-take")
    finally:
        try:
            b.quit()
        except Exception:
            pass


def save():
    """12-17 (e), `B-384`: a run's output in the Builds window — Show on a text file, none on a program, and
    Save saying it is reading while it reads. `run.sh` made `press-save`, a build of seconds on B's runner."""
    spawn("Repositories")
    wait("""const s=R.querySelector('select[data-field="repos-whose"]'); return s && [...s.options].some(o=>o.text.includes('system-backend')) ? 1 : null;""",
         "B in the whose picker", 120, 1)
    pick("repos-whose", "system-backend")
    wait("return R.querySelector('[data-key=\"r|press-save\"]')?1:null", "the press-save repository", 180, 1)
    js("""const r=R.querySelector('[data-key="r|press-save"]'); (r.querySelector('button')||r).click(); return 1;""")
    wait("return R.querySelector('[data-field=\"repos-build\"]')?1:null", "the Build button", 120, 1)
    js("R.querySelector('[data-field=\"repos-build\"]').click(); return 1;")
    log("pressed Build")
    time.sleep(2)
    js("const b=R.querySelector('[data-field=\"repos-open-builds\"]'); if(b){b.click(); return 1;} return null;")
    files = """const t=R.querySelector('[data-field="builds-files"]'); if(!t) return null;
               return [...t.querySelectorAll('tr[data-key^="file|"]')].map(r=>({key:r.dataset.key,
                       buttons:[...r.querySelectorAll('button')].map(b=>b.textContent.trim())}));"""
    seen = None
    rows = None
    end = time.time() + 300
    while time.time() < end and not rows:
        st = js("""const o=R.querySelector('[data-field="builds-open"]');
                   return {open: o ? o.innerText.replace(/\\s+/g,' ').slice(0,400) : null,
                           runs: [...R.querySelectorAll('[data-field="builds-run-row"]')].map(r=>r.innerText.replace(/\\s+/g,' ').trim()),
                           buttons: o ? [...o.querySelectorAll('button')].map(b=>b.textContent.trim()) : []};""")
        if st != seen:
            log("builds window", **st)
            shot("builds")
            seen = st
        rows = js("const f=(()=>{" + files + "})(); return f && f.length ? f : null;")
        if not rows and not st["open"]:
            # An ended run is opened by its row's own button, as a person opens it.
            js("""for (const r of R.querySelectorAll('[data-field="builds-run-row"]')) { if (/^press-save/.test(r.innerText.trim()) && /Succeeded/.test(r.innerText)) {
                    const b=r.querySelector('button'); if (b) { b.click(); return 1; } } } return null;""")
        time.sleep(2)
    if not rows:
        raise SystemExit("timeout: the run's output files")
    log("OUTPUT FILES", rows=rows)
    shot("files")
    by = {r["key"]: r["buttons"] for r in rows}
    text_btns, prog_btns = by.get("file|hello.txt", []), by.get("file|prog", [])
    log("SHOW ON TEXT", present="Show" in text_btns, buttons=text_btns)
    log("SHOW ON PROGRAM", present="Show" in prog_btns, buttons=prog_btns)
    js("""const r=R.querySelector('tr[data-key="file|hello.txt"]'); for (const b of r.querySelectorAll('button')) if (b.textContent.trim()==='Show') { b.click(); return 1; } return null;""")
    shown = wait("const t=R.querySelector('[data-field=\"builds-file-text\"]'); return t ? t.innerText : null;", "the text shown", 60, 0.25)
    log("SHOWN", text=shown)
    js("""const r=R.querySelector('tr[data-key="file|prog"]'); for (const b of r.querySelectorAll('button')) if (b.textContent.trim()==='Save') { b.click(); return 1; } return null;""")
    t0 = time.time()
    saying = None
    gone = None
    end = time.time() + 120
    while time.time() < end and gone is None:
        line = js("const l=R.querySelector('[data-field=\"builds-saving\"]'); return l ? l.innerText : null;")
        if line and saying is None:
            saying = line
            log("SAVING LINE", after_s=round(time.time() - t0, 2), text=line)
            shot("saving")
        if saying is not None and not line:
            gone = round(time.time() - t0, 2)
        time.sleep(0.05)
    failed = js("const e=[...R.querySelectorAll('.error, [class*=error]')].map(x=>x.innerText).filter(t=>/Not saved/.test(t)); return e.length ? e : null;")
    log("SAVE ENDED", after_s=gone, saw_line=saying is not None, failed=failed)
    shot("saved")


try:
    wait("return R.querySelector('button.spawn-btn')?1:null", "app boot", 180)
    log("booted")
    if PHASE == "boot":
        # The first launch: B makes its own peer folder, which `run.sh` then gives a runner.
        raise SystemExit(0)
    d.set_window_size(1600, 1000)
    time.sleep(1)
    shot("boot")
    if PHASE == "grants":
        grants()
        raise SystemExit(0)

    if PHASE == "save":
        save()
        raise SystemExit(0)

    spawn("Repositories")
    # Whose: our B (a native peer) — the picker's options.
    wait("return R.querySelector('select[data-field=\"repos-whose\"]')?1:null", "repos whose", 60)
    log("whose options", options=selects("repos-whose"))
    wait("""const s=R.querySelector('select[data-field="repos-whose"]'); return s && [...s.options].some(o=>o.text.includes('system-backend')) ? 1 : null;""",
         "B in the whose picker", 120, 1)
    log("pick B", r=pick("repos-whose", "system-backend"))
    time.sleep(1)
    # B adds the folders it was started with one after another; a person presses Refresh until both show.
    wait("""if (R.querySelector('[data-key="r|entity-core-rust"]') && R.querySelector('[data-key="r|entity-browser-rust"]')) return 1;
            return null;""",
         "both repositories", 180, 1)
    shot("catalog")
    js("""for (const r of R.querySelectorAll('[data-field="repos-row"]')) { if (r.dataset.key==='r|entity-browser-rust') {
            const b=r.querySelector('button'); (b||r).click(); return 1; } } return null;""")
    wait("return R.querySelector('[data-field=\"repos-file-row\"]')?1:null", "repos tree", 180, 1)
    log("toolbar", bar=rect(".fm-toolbar"), whose=rect('select[data-field="repos-whose"]'),
        repo=rect('select[data-field="repos-repo"]'), version=rect('select[data-field="repos-version"]'),
        compare=rect('select[data-field="repos-compare"]'))
    shot("opened")

    if PHASE == "layout":
        js("""for (const r of R.querySelectorAll('[data-field="repos-file-row"]')) { if (r.dataset.key==='f|Makefile') {
                (r.querySelector('button')||r).click(); return 1; } } return null;""")
        wait("return R.querySelector('[data-field=\"repos-viewer\"] .CodeMirror')?1:null", "viewer", 60)
        time.sleep(2)
        for (w, h) in [(1600, 1000), (760, 1000), (560, 900)]:
            d.set_window_size(w, h)
            time.sleep(2)
            log("layout", size=[w, h], split=rect(".fm-split"), tree=rect(".fm-tree"), pane=rect(".fm-pane"),
                viewer=rect('[data-field="repos-viewer"]'), body=rect('[data-field="repos"]'),
                bar=rect(".fm-toolbar"),
                content=js("""const b=R.querySelector('[data-field="repos"]'); let e=b; while(e && !(e.classList&&e.classList.contains('window-content'))) e=e.parentElement;
                              if(!e) return null; return {h:e.clientHeight, sh:e.scrollHeight};"""))
            shot(f"layout-{w}x{h}")
        # Falsify: the old rules back (no `contain`, the old rows), same session, same file, column mode.
        js("""const st=document.createElement('style'); st.id='old-css';
              st.textContent='.fm-split > .fm-tree, .fm-split > .fm-pane { contain: none !important; } .fm-split { grid-template-rows: none !important; }';
              R.appendChild(st); return 1;""")
        time.sleep(2)
        log("layout OLD CSS", size=[560, 900], split=rect(".fm-split"), tree=rect(".fm-tree"), pane=rect(".fm-pane"),
            viewer=rect('[data-field="repos-viewer"]'), body=rect('[data-field="repos"]'))
        shot("layout-old-css-560x900")
        js("const st=R.getElementById?R.getElementById('old-css'):R.querySelector('#old-css'); if(st) st.remove(); return 1;")
        time.sleep(1)
        log("layout NEW CSS again", split=rect(".fm-split"), body=rect('[data-field="repos"]'))
        d.set_window_size(1600, 1000)
        raise SystemExit(0)

    # ---- the press ----
    js("const b=R.querySelector('[data-field=\"repos-build\"]'); if(b){b.click(); return 1;} return null;")
    log("pressed Build")
    time.sleep(2)
    log("build line", text=text('[data-field="repos-build-state"]'))
    shot("pressed")
    js("const b=R.querySelector('[data-field=\"repos-open-builds\"]'); if(b){b.click(); return 1;} return null;")
    time.sleep(2)
    shot("builds-opened")

    seen_open = None
    last_len = -1
    # A cold machine builds the step's image first (`FRESH_STORE=1`, `B-406`): PRESS_BUILD_S raises the wait.
    deadline = time.time() + int(os.environ.get("PRESS_BUILD_S", 40 * 60))
    while time.time() < deadline:
        st = js("""const o=R.querySelector('[data-field="builds-open"]');
                   const rows=[...R.querySelectorAll('[data-field="builds-run-row"]')].map(r=>r.innerText.replace(/\\s+/g,' ').trim());
                   const live=R.querySelector('[data-field="builds-live-log"]');
                   const lg=R.querySelector('[data-field="builds-log"]');
                   let box=null; if(live){box={top:live.scrollTop,ch:live.clientHeight,sh:live.scrollHeight};}
                   return {head:o?(o.querySelector('h3,h4,.card-title')||o).innerText.split('\\n')[0]:null,
                           state:o?[...o.querySelectorAll('td')].slice(0,2).map(t=>t.innerText).join(' | '):null,
                           live_len: live?live.innerText.length:null, live_tail: live?live.innerText.slice(-160):null,
                           log_text: lg?lg.innerText.slice(0,160):null, box, rows,
                           build_line: (R.querySelector('[data-field="repos-build-state"]')||{}).innerText||null,
                           preparing: (R.querySelector('[data-field="builds-preparing"]')||{}).innerText||null,
                           runner: (R.querySelector('[data-field="builds-runner"]')||{}).innerText||null};""")
        # `B-406`: a step getting its image ready shows a line before its run exists; it is watched too.
        key = (st["head"], st["state"], st["preparing"], len(st["rows"]))
        if key != seen_open:
            log("open changed", **st)
            shot("open-" + (st["head"] or "none").replace(" ", "_").replace("/", "_")[:60])
            seen_open = key
        elif st["live_len"] is not None and st["live_len"] != last_len:
            log("live grew", head=st["head"], live_len=st["live_len"], tail=st["live_tail"], box=st["box"])
        last_len = st["live_len"] if st["live_len"] is not None else last_len
        rows = st["rows"]
        going = [r for r in rows if "Running" in r or "Starting" in r]
        # B walks the build and the line follows B's record (`repos.build_ended`): its word ends the press.
        if st["build_line"] and " built this version" in st["build_line"]:
            log("all ended", **st)
            shot("ended")
            break
        # The card's title is upper-cased by its style, and innerText reads it so.
        if rows and not going and st["head"] and "STEP APP" in st["head"].upper().replace("\u2068", "").replace("\u2069", "") \
                and "Running" not in (st["state"] or ""):
            log("all ended", **st)
            shot("ended")
            break
        if st["build_line"] and "did not build" in st["build_line"]:
            log("build failed", **st)
            shot("failed")
            time.sleep(8)
            shot("failed-later")
            break
        time.sleep(5)
finally:
    json.dump(TIMELINE, open(f"{S}/timeline-{PHASE}.json", "w"), indent=1, ensure_ascii=False)
    try:
        # The desktop outlives its window: quit it, so a run leaves nothing behind.
        d.execute_script("try { window.__TAURI_INTERNALS__.invoke('quit_app'); } catch (e) {} return 1;")
        time.sleep(2)
    except Exception:
        pass
    try:
        d.quit()
    except Exception:
        pass
