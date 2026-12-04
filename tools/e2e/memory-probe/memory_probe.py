#!/usr/bin/env python3
"""Where does the tab's memory go, and does closing or deleting give any back?

One headless Firefox, one profile. The figure is the System Monitor's own
`monitor-wasm` line (`data-value`, exact bytes: `wasm_bindgen::memory()`'s
buffer), so the probe reads what a person would read, not a private hook.

    python3 tools/e2e/memory-probe/memory_probe.py http://host.containers.internal:8494/ \
        [--webdriver=http://localhost:4481] [--files=20] [--mb=10] [--keep=1] [--want-arm=DurableWorker]
        [--budget-boot-mib=32] [--budget-reload-over-boot-mib=8]

`make memory-probe` is the in-image way to run it (serves dist/ on localhost — a
secure context, so `?worker=1` can reach the Worker arm). The arm is ASSERTED:
`--want-arm`, defaulting from the URL, and a mismatch refuses to print numbers.

`--keep=1` is the control: the same run without the delete.

Readings, in order:
  boot      a fresh profile, System Monitor open
  added     after N files of M MB land in the File Manager (one pick)
  closed    after the File Manager window is closed
  deleted   after every one of those files is deleted
  reloaded  after a reload of the same profile (boot replays the store)

Exit 0 when every reading was taken; the numbers are the result, not a verdict.
Exit 3 when the instance died (the shell's detector says `dead`): the run stops there.
Exit 4 when a `--budget-*` was given and exceeded.
Exit 5 when the save gate (`--quota-filler-mib`, needs `--keep=1`) is red: not told the disk is full,
not recovered once space came back, or a file lost across the reload.

`--quota-kib=N` gives Firefox a real storage limit of N KiB, so a big enough upload meets a genuine
`QuotaExceededError`; the run then prints what the save banner says (`B-153` P0.5).
`--quota-filler-mib=M` first fills M MiB of that quota with another database of the same origin and
deletes it after the upload failed: space coming back, so the run shows whether saving RESUMES.
⚠ Firefox gives one origin a FIFTH of the global limit, never under 10 MiB, and compresses IndexedDB
values — so the filler is random bytes, and `--quota-kib=256000` is an origin limit of ~50 MiB.

Append `?allocfail=<bytes>` to the URL to make the allocator refuse any single
request that large (`src/shell/monitor/alloc.rs`, a test affordance). With files above
it, the run measures the real path from Rust's abort to the banner.
"""
import json
import sys
import time
import urllib.request

SR = "const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;"


def wd(method, url, body=None, timeout=600):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read() or b"{}")


class Selenium:
    """A WebDriver session: Firefox or Chromium on a Selenium node."""

    def __init__(self, base, caps):
        self.base = base
        self.sid = wd("POST", f"{base}/session", caps)["value"]["sessionId"]
        wd("POST", f"{base}/session/{self.sid}/timeouts", {"script": 300000})

    def js(self, src, args=None):
        return wd("POST", f"{self.base}/session/{self.sid}/execute/sync", {"script": src, "args": args or []})["value"]

    def jsa(self, src, args=None):
        return wd("POST", f"{self.base}/session/{self.sid}/execute/async", {"script": src, "args": args or []})["value"]

    def goto(self, url):
        wd("POST", f"{self.base}/session/{self.sid}/url", {"url": url})

    def refresh(self):
        wd("POST", f"{self.base}/session/{self.sid}/refresh", {})

    def sleep(self, secs):
        time.sleep(secs)

    def quit(self):
        wd("DELETE", f"{self.base}/session/{self.sid}")


class WebKitGtk:
    """⭐ `B-153` P0.6: the engine the Tauri desktop app runs, driven directly.

    WebKitGTK (webkit2gtk 4.1, what Tauri 2 links) in a GTK window under xvfb, with
    a persistent data directory so a reload reads back what was saved. The same JS
    the Selenium arms run, through `run_javascript`; a script's `return` and its
    `arguments` are kept by wrapping it in a function. The GTK main loop is pumped
    whenever this waits, so the UI process keeps serving the page.
    """

    def __init__(self, data_dir="/tmp/memory-probe-webkit"):
        import gi
        gi.require_version("WebKit2", "4.1")
        gi.require_version("Gtk", "3.0")
        from gi.repository import GLib, Gtk, WebKit2
        self.GLib = GLib
        Gtk.init(None)
        manager = WebKit2.WebsiteDataManager(base_data_directory=data_dir + "/data",
                                             base_cache_directory=data_dir + "/cache")
        context = WebKit2.WebContext.new_with_website_data_manager(manager)
        self.view = WebKit2.WebView.new_with_context(context)
        settings = self.view.get_settings()
        settings.set_enable_write_console_messages_to_stdout(False)
        settings.set_enable_developer_extras(True)
        self.window = Gtk.Window()
        self.window.set_default_size(1400, 1000)
        self.window.add(self.view)
        self.window.show_all()
        print(f"  webkit    {WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}", flush=True)

    def sleep(self, secs):
        end = time.time() + secs
        ctx = self.GLib.MainContext.default()
        while time.time() < end:
            while ctx.pending():
                ctx.iteration(False)
            time.sleep(0.01)

    def _eval(self, script):
        box = {}

        def done(view, result, _data):
            try:
                box["v"] = view.run_javascript_finish(result).get_js_value().to_string()
            except Exception as e:  # a thrown script is a value to report, not a crash
                box["e"] = str(e)

        self.view.run_javascript(script, None, done, None)
        ctx = self.GLib.MainContext.default()
        while not box:
            ctx.iteration(True)
        if "e" in box:
            raise RuntimeError(f"script failed: {box['e']}")
        v = box["v"]
        return None if v in (None, "undefined", "null") else json.loads(v)

    def js(self, src, args=None):
        return self._eval(f"JSON.stringify((function(){{{src}\n}}).apply(null,{json.dumps(args or [])}))")

    def jsa(self, src, args=None, timeout=300):
        self._eval("window.__probeAsync=undefined;(function(){" + src + "\n}).apply(null," + json.dumps(args or [])
                   + ".concat([v=>{window.__probeAsync=JSON.stringify(v===undefined?null:v);}]));'started'")
        end = time.time() + timeout
        while time.time() < end:
            v = self._eval("window.__probeAsync===undefined?'\"__pending__\"':window.__probeAsync")
            if v != "__pending__":
                return v
            self.sleep(0.2)
        raise RuntimeError("async script did not finish")

    def goto(self, url):
        self.view.load_uri(url)
        self.sleep(1)

    def refresh(self):
        self.view.reload()
        self.sleep(1)

    def quit(self):
        self.window.destroy()


def windows(title):
    return SR + ("const out=[];for(const sec of r.querySelectorAll('section.window')){"
                 "const h=sec.querySelector('header h3');"
                 f"if(h&&h.textContent.trim()==='{title}')out.push(sec);}}"
                 "const w=out.length?out[out.length-1]:null;")


def spawn(label):
    return SR + ("for(const b of r.querySelectorAll('button.spawn-btn')){"
                 f"if(b.textContent.trim()==='+ {label}'){{b.click();return 'clicked';}}}}return 'no-btn';")


WASM = windows("System Monitor") + (
    "if(!w)return null;const e=w.querySelector('[data-field=\"monitor-wasm\"]');"
    "return e?Number(e.getAttribute('data-value')):null;")
FILES = windows("File Manager")
ADD = FILES + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [n,mb]=arguments;const dt=new DataTransfer();"
    "for(let k=0;k<n;k++){const a=new Uint8Array(mb*1048576);let x=(0x9e3779b9^k)>>>0;"
    "for(let i=0;i<a.length;i+=4){x=(Math.imul(x,1664525)+1013904223)>>>0;a[i]=x>>>24;a[i+1]=x>>>16;a[i+2]=x>>>8;a[i+3]=x;}"
    "dt.items.add(new File([a],'mem-'+String(k).padStart(3,'0')+'.bin',{type:'application/octet-stream'}));}"
    "inp.files=dt.files;inp.dispatchEvent(new Event('change'));return 'sent';")
ROWS = FILES + (
    "if(!w)return -1;let c=0;for(const r of w.querySelectorAll('[data-field=\"files-row\"]')){"
    "if((r.getAttribute('data-file-name')||'').startsWith('mem-'))c++;}return c;")
REMOVE_ONE = FILES + (
    "if(!w)return 'no-window';const c=w.querySelector('[data-field=\"files-delete-confirm\"]');"
    "if(c){c.click();return 'confirmed';}"
    "for(const b of w.querySelectorAll('[data-field=\"files-remove\"]')){"
    "if((b.getAttribute('data-file-name')||'').startsWith('mem-')){b.click();return 'asked';}}return 'none';")
CLOSE = FILES + "if(!w)return 'none';const c=w.querySelector('header .close');if(!c)return 'no-close';c.click();return 'closed';"
BOOT = SR + "return r.querySelector('button.spawn-btn')?'booted':'no';"
IFRAMES = SR + "return r.querySelectorAll('iframe').length+document.querySelectorAll('iframe').length;"


FILL = ("const mib=arguments[0];const done=arguments[arguments.length-1];"
        "const r=indexedDB.open('probe-filler',1);r.onupgradeneeded=()=>r.result.createObjectStore('f');"
        "r.onerror=()=>done('open failed: '+r.error);r.onsuccess=()=>{const db=r.result;"
        "const t=db.transaction('f','readwrite');for(let i=0;i<mib;i++){const b=new Uint8Array(1048576);"
        "for(let o=0;o<b.length;o+=65536)crypto.getRandomValues(b.subarray(o,o+65536));t.objectStore('f').put(b,i);}"
        "t.oncomplete=()=>{db.close();done('wrote '+mib+' MiB');};t.onabort=()=>{db.close();done('aborted: '+t.error);};};")
ESTIMATE = ("const done=arguments[arguments.length-1];navigator.storage.estimate()"
            ".then(e=>done('usage '+(e.usage/1048576).toFixed(1)+' MiB of '+(e.quota/1048576).toFixed(1)+' MiB'))"
            ".catch(x=>done('estimate failed: '+x));")
UNFILL = ("const done=arguments[arguments.length-1];const r=indexedDB.deleteDatabase('probe-filler');"
          "r.onsuccess=()=>done('deleted');r.onerror=()=>done('delete failed: '+r.error);r.onblocked=()=>done('blocked');")
SAVING = ("const b=document.getElementById('save-failing-banner');"
          "return {banner: b ? b.getAttribute('data-verdict') : null, text: b ? b.textContent : null};")


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = {a.split("=", 1)[0][2:]: a.split("=", 1)[1] for a in argv[1:] if a.startswith("--") and "=" in a}
    base = opt.get("webdriver", "http://localhost:4481").rstrip("/")
    n, mb = int(opt.get("files", "20")), int(opt.get("mb", "10"))
    # `--engine=chrome` (B-153 P0.6): the same probe in Chromium. Every figure before it was Firefox.
    engine = opt.get("engine", "firefox")
    if engine == "chrome":
        if "quota-kib" in opt:
            print("--quota-kib is a Firefox pref; refusing rather than measuring an unlimited disk", flush=True)
            return 2
        caps = {"capabilities": {"alwaysMatch": {"browserName": "chrome", "goog:chromeOptions": {
            "args": ["--headless=new", "--window-size=1400,1000"]}}}}
    elif engine == "webkit":
        if "quota-kib" in opt:
            print("--quota-kib is a Firefox pref; refusing rather than measuring an unlimited disk", flush=True)
            return 2
        caps = None
    elif engine == "firefox":
        ff = {"args": ["-headless", "-width", "1400", "-height", "1000"]}
        if "quota-kib" in opt:
            # A small, REAL quota: Firefox's own limit, so IndexedDB refuses with a genuine QuotaExceededError.
            ff["prefs"] = {"dom.quotaManager.temporaryStorage.fixedLimit": int(opt["quota-kib"])}
        caps = {"capabilities": {"alwaysMatch": {"browserName": "firefox", "moz:firefoxOptions": ff}}}
    else:
        print(f"--engine must be firefox, chrome or webkit (got {engine!r})", flush=True)
        return 2
    drv = WebKitGtk() if engine == "webkit" else Selenium(base, caps)
    print(f"  engine    {engine}", flush=True)
    js, jsa, sleep = drv.js, drv.jsa, drv.sleep

    def poll(fn, secs, every=1.0):
        end = time.time() + secs
        while time.time() < end:
            v = fn()
            if v:
                return v
            sleep(every)
        return None

    # ⛔ A probe that claims an arm must ASSERT the arm it got (Makefile, `desktop-probe`): an insecure
    # origin silently downgrades `?worker=1` to Direct on an ephemeral profile. main.rs logs the arm.
    want_arm = opt.get("want-arm") or ("DurableWorker" if "worker=1" in url else "DurableDirectIdb")
    arm_js = ("const e=(window.__entity_browser_log||[]).map(e=>JSON.stringify(e))"
              ".find(s=>s.includes('peer host arm selected'));"
              "const m=e&&e.match(/storage_status = ([A-Za-z]+)/);return m?m[1]:null;")

    def boot():
        if not poll(lambda: js(BOOT) == "booted", 90):
            raise SystemExit("did not boot")
        arm = poll(lambda: js(arm_js), 30)
        print(f"  arm       {arm}", flush=True)
        if arm != want_arm:
            raise SystemExit(f"ARM MISMATCH: booted {arm}, the probe was asked to measure {want_arm}. "
                             "An insecure origin (not localhost/https) cannot reach the Worker arm.")
        js(spawn("System Monitor"))
        return poll(lambda: js(WASM), 30)

    readings = []
    # `--quota-filler-mib` makes this a GATE on saving under a full disk (B-153 P0.5): told, recovered, kept.
    save_gate = {}

    def read(label, settle=5):
        sleep(settle)
        v = js(WASM)
        readings.append((label, v))
        extra = js(SR + "const f=k=>{const e=r.querySelector('[data-field=\\\"'+k+'\\\"]');return e?Number(e.getAttribute('data-value')):null;};"
                   "return [f('monitor-wasm-in-use'), f('monitor-store-resident'), f('monitor-store-pending'), f('monitor-store-resident-large'), f('monitor-wasm-peak')];") or [None] * 5
        mib = lambda b: "—" if b is None else f"{b / 1048576:.1f}"
        print(f"  {label:<9} wasm {v / 1048576:8.1f} MiB   in use {mib(extra[0]):>6} (peak {mib(extra[4])})   stored in memory {mib(extra[1]):>6}"
              f" (large {mib(extra[3])})   pending {extra[2]}   iframes {js(IFRAMES)}", flush=True)

    try:
        drv.goto(url)
        boot()
        read("boot")
        if "quota-filler-mib" in opt:
            # Take most of the quota with ANOTHER database of the same origin, so the upload fails and
            # deleting this one later is space coming back — the recovery path, for real.
            filled = jsa(FILL, [int(opt["quota-filler-mib"])])
            print(f"  filler    {filled}; {jsa(ESTIMATE)}", flush=True)
        js(spawn("File Manager"))
        poll(lambda: js(FILES + "return !!w;"), 30)
        t0 = time.time()
        print(f"  adding {n} × {mb} MiB: {poll(lambda: js(ADD, [n, mb]) == 'sent', 30)}", flush=True)
        got = poll(lambda: js(ROWS) == n, 120 + 10 * n)
        print(f"  all {n} listed: {bool(got)} in {time.time() - t0:.1f}s", flush=True)
        read("added", settle=10)
        # Is the page still alive, and what did it say? A trapped WASM instance leaves its last DOM in place,
        # so a reading after a failure can be stale: count log entries 3 s apart and print every warn/error.
        n0 = js("return (window.__entity_browser_log||[]).length")
        sleep(3)
        n1 = js("return (window.__entity_browser_log||[]).length")
        bad = js("return (window.__entity_browser_log||[]).filter(e=>/warn|error/i.test(JSON.stringify(e).slice(0,80)))"
                 ".slice(-25).map(e=>JSON.stringify(e).slice(0,300))") or []
        print(f"  log entries {n0} -> {n1} over 3 s; last warn/error lines:", flush=True)
        for b in bad:
            print("    " + b, flush=True)
        # What the PERSON sees: the shell's dead-instance verdict, and whether its banner is up (B-153 —
        # an out-of-memory abort used to leave `isolated` and a frozen screen). A dead instance ends the run.
        watch = js("var w=window.__ENTITY_INSTANCE_WATCH__;return w?{verdict:w.verdict,cause:w.cause,traps:w.traps,"
                   "oom:w.oom,banner:!!document.getElementById('entity-dead-instance')}:null")
        print(f"  instance: {json.dumps(watch)}", flush=True)
        # The first distinct ignored errors, as text: a silent "{}" is how a full disk hid ~11 of them.
        if "quota-filler-mib" in opt:
            # ⛔ A failing save must not throw: a once-closure on the transaction's `error` was invoked once per
            # failed request, ~11 "ignored" errors per run, and the double destroy corrupted the heap (B-153).
            thrown = js("return (window.__entity_browser_log||[]).filter(e=>(e.args||[]).join(' ').includes('post-start, ignored')).length")
            save_gate[f"nothing thrown while saving failed (ignored errors {thrown}, traps {(watch or {}).get('traps')})"] = \
                thrown == 0 and not (watch or {}).get("traps")
        for e in js("const seen=new Set();return (window.__entity_browser_log||[]).map(e=>(e.args||[]).join(' '))"
                    ".filter(s=>s.includes('post-start, ignored')).filter(s=>{const k=s.slice(0,160);"
                    "if(seen.has(k))return false;seen.add(k);return true;}).slice(0,6).map(s=>s.slice(0,700))") or []:
            print("  ignored:  " + e.replace("\n", "\n            "), flush=True)
        if watch and watch.get("traps"):
            # The FIRST trap is the evidence; the rest are echoes of it (recovery-and-diagnostics).
            first = js("var f=(window.__ENTITY_INSTANCE_WATCH__||{}).first;return f?f.message+'\\n'+f.stack.slice(0,2500):null")
            print("  first trap:\n    " + str(first).replace("\n", "\n    "), flush=True)
        if "quota-kib" in opt:
            # Saving takes a few backed-off retries to be told (FAILURES_BEFORE_TELLING); a full disk is told at once.
            saving = poll(lambda: js(SAVING) if (js(SAVING) or {}).get("banner") else None, 30) or js(SAVING)
            print(f"  saving:   {json.dumps(saving)}", flush=True)
            save_gate["told full"] = (saving or {}).get("banner") == "full"
            print(f"  storage   {jsa(ESTIMATE)}", flush=True)
            # The store's own account, FIRST lines first: the first failure is the cause, later ones are echoes.
            for line in js("return (window.__entity_browser_log||[]).map(e=>JSON.stringify(e))"
                           ".filter(s=>s.includes('idb flush')||s.includes('idb: ')).slice(0,10).map(s=>s.slice(0,330))") or []:
                print("    " + line, flush=True)
        if watch and watch.get("verdict") == "dead":
            print(json.dumps({"files": n, "mb": mb, "readings": readings, "instance": watch}))
            return 3
        js(CLOSE)
        read("closed")
        js(spawn("File Manager"))
        poll(lambda: js(FILES + "return !!w;"), 30)
        poll(lambda: js(ROWS) == n, 30)
        for _ in range(0 if "keep" in opt else 4 * n + 4):
            if js(REMOVE_ONE) == "none":
                break
            sleep(0.4)
        print(f"  listed after delete: {js(ROWS)}", flush=True)
        if "quota-filler-mib" in opt:
            print(f"  filler    {jsa(UNFILL)}; {jsa(ESTIMATE)}", flush=True)
        if "quota-kib" in opt:
            # Recovery: space comes back (the filler is deleted; a delete of our own files frees nothing until
            # the store collects, `B-153` P4), the next backed-off flush fits, and the banner goes.
            t0 = time.time()
            gone = poll(lambda: (js(SAVING) or {}).get("banner") is None, 90, every=2)
            print(f"  saving after delete: banner gone={bool(gone)} in {time.time() - t0:.0f}s; {jsa(ESTIMATE)}", flush=True)
            save_gate["recovered once space came back"] = bool(gone)
            hl = js("var h=window.__entity_browser_log||[];return h.map(e=>JSON.stringify(e)).filter(s=>s.includes('idb flush')).slice(-2).map(s=>s.slice(60,330))")
            for line in hl or []:
                print("    last: " + line, flush=True)
            for line in js("return (window.__entity_browser_log||[]).map(e=>JSON.stringify(e))"
                           ".filter(s=>s.includes('idb flush: recovered')||s.includes('saving: the verdict')).slice(-3)"
                           ".map(s=>s.slice(0,300))") or []:
                print("    " + line, flush=True)
        js(CLOSE)
        read("deleted")
        drv.refresh()
        boot()
        read("reloaded")
        js(spawn("File Manager"))
        poll(lambda: js(FILES + "return !!w;"), 30)
        sleep(3)
        after_reload = js(ROWS)
        print(f"  listed after reload: {after_reload}", flush=True)
        if "quota-filler-mib" in opt:
            save_gate[f"all {n} files survive the reload"] = after_reload == n
    finally:
        drv.quit()
    print(json.dumps({"files": n, "mb": mb, "readings": readings}))
    if not all(v for _, v in readings):
        return 1
    # Budgets (`PLAN-2026-11-15-a` §4), asserted only when asked for, so a measurement run stays one.
    got = dict(readings)
    over = []
    if "budget-boot-mib" in opt and got["boot"] > float(opt["budget-boot-mib"]) * 1048576:
        over.append(f"boot {got['boot'] / 1048576:.1f} MiB > {opt['budget-boot-mib']} MiB")
    if "budget-reload-over-boot-mib" in opt and "keep" not in opt and \
            got["reloaded"] - got["boot"] > float(opt["budget-reload-over-boot-mib"]) * 1048576:
        over.append(f"reload after delete is {(got['reloaded'] - got['boot']) / 1048576:.1f} MiB over boot "
                    f"> {opt['budget-reload-over-boot-mib']} MiB (D9-residency: a deleted file is still held)")
    for o in over:
        print(f"  OVER BUDGET: {o}", flush=True)
    if save_gate:
        for what, ok in save_gate.items():
            print(f"  SAVE GATE {'✓' if ok else '✗ RED'}  {what}", flush=True)
        if not all(save_gate.values()):
            return 5
    return 4 if over else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
