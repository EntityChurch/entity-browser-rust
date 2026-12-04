#!/usr/bin/env python3
"""What does an app cost the tab while it runs, and what is left when it closes?

Firefox's own `about:memory`, read from a second tab of the same session, so the
figures cover everything the engine attributes to our page and its app frames:
WASM heaps, compiled code, JS objects, strings, DOM, and the frames themselves.

    make preview SCENARIO=memory APPS_SRC=../entity-apps/dist     # serves :8600
    python3 tools/e2e/memory-probe/apps_memory_probe.py http://host.containers.internal:8600/ \
        [--webdriver=http://localhost:4481] [--settle=12] [--only=wordsmith,iade] [--repeat=3] [--reload=1]

For every app card: open it (snapshot), go back to the grid (snapshot). Then close
the Apps window (snapshot), and press about:memory's *Minimize memory usage*
(GC + CC, snapshot). Anything still held after the last one is retained, not
garbage the collector had not reached yet.
"""
import json
import re
import sys
import time
import urllib.request

SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
BOOT = SR + "return sr&&sr.querySelector('button.spawn-btn')?'booted':'no';"
SPAWN = SR + ("for(const b of sr.querySelectorAll('button.spawn-btn')){"
              "if(b.textContent.trim()==='+ '+arguments[0]){b.click();return 'clicked';}}return 'no-btn';")
CARDS = SR + "return [...sr.querySelectorAll('.app-card')].map(c=>(c.textContent||'').trim().split('\\n')[0].slice(0,40));"
CLICK = SR + "const c=[...sr.querySelectorAll('.app-card')][arguments[0]];if(!c)return 'none';c.click();return 'clicked';"
BACK = SR + "const b=sr.querySelector('.gm-back');if(!b)return 'no-back';b.click();return 'back';"
FRAMES = SR + "return sr.querySelectorAll('iframe').length;"
CLOSE_ALL = SR + ("let n=0;for(const c of sr.querySelectorAll('section.window header .close')){c.click();n++;}return n;")
WASM = SR + ("const e=sr.querySelector('[data-field=\"monitor-wasm\"]');return e?Number(e.getAttribute('data-value')):null;")


def wd(base, method, path, body=None, timeout=600):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(base + path, data=data, method=method, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read() or b"{}")


MB = re.compile(r"([\d.]+) MB")


def mb(line):
    m = MB.search(line)
    return float(m.group(1)) if m else 0.0


def summarize(text, host):
    """The figures worth comparing across snapshots, from about:memory's text."""
    out = {"processes": {}}
    lines = text.splitlines()
    # The process list: a name line, its MB, its pid.
    for k, l in enumerate(lines):
        if l.startswith("(pid ") and k >= 2 and lines[k - 1].endswith(" MB"):
            out["processes"].setdefault(lines[k - 2].strip(), 0.0)
            out["processes"][lines[k - 2].strip()] += mb(lines[k - 1])
    out["resident_total"] = mb(next((l for l in lines if l.startswith("Total resident memory")), ""))
    # Every content process that carries our page or a frame of it.
    keep = {}
    sec = None
    for l in lines:
        if re.match(r"^\S.* \(pid \d+.*\)", l) and "Main Process" not in l:
            sec = l
        if l.startswith("Other Measurements"):
            sec = None
        if sec is None or " MB" not in l:
            continue
        depth = l.count("│") + (1 if ("├" in l or "└" in l) else 0)
        name = l.split("──", 1)[-1].strip() if "──" in l else l.strip()
        name = re.sub(r"^[\d.]+ MB \([\d.]+%\) (--|──|\+\+) ", "", name)
        hit = (host in name or "srcdoc" in name or "detached" in name or "ghost" in name
               or name in ("explicit", "heap-unclassified")
               or (depth <= 9 and mb(l) >= 4.0 and any(t in name for t in (
                   "class(ArrayBuffer)", "WebAssembly", "strings", "dom", "layout", "workers", "worker(", "window("))))
        if hit:
            keep.setdefault(sec.split(" (pid")[0] + " · " + name, mb(l))
    out["detail"] = keep
    return out


def main(argv):
    url = next((a for a in argv[1:] if not a.startswith("--")), None)
    if not url:
        print(__doc__)
        return 2
    opt = {a.split("=", 1)[0][2:]: a.split("=", 1)[1] for a in argv[1:] if a.startswith("--") and "=" in a}
    base = opt.get("webdriver", "http://localhost:4481").rstrip("/")
    settle = float(opt.get("settle", "12"))
    only = [s.strip().lower() for s in opt.get("only", "").split(",") if s.strip()]
    host = re.sub(r"^https?://", "", url).split("/")[0]
    caps = {"capabilities": {"alwaysMatch": {"browserName": "firefox",
            "moz:firefoxOptions": {"args": ["-headless", "-width", "1400", "-height", "1000"]}}}}
    sid = wd(base, "POST", "/session", caps)["value"]["sessionId"]
    S = f"/session/{sid}"
    wd(base, "POST", S + "/timeouts", {"script": 120000})

    def js(src, args=None):
        return wd(base, "POST", S + "/execute/sync", {"script": src, "args": args or []})["value"]

    snaps = []
    app_tab = None
    mem_tab = None

    def to(handle):
        wd(base, "POST", S + "/window", {"handle": handle})

    def snapshot(label, minimize=False):
        to(mem_tab)
        wd(base, "POST", S + "/url", {"url": "about:memory"})
        time.sleep(1.5)
        if minimize:
            js("const b=[...document.querySelectorAll('button')].find(b=>b.textContent.trim()==='Minimize memory usage');b&&b.click();")
            time.sleep(8)
        js("const b=document.getElementById('measureButton');b&&b.click();")
        text = ""
        for _ in range(30):
            time.sleep(1)
            text = js("return document.body.innerText")
            if "Total resident memory" in text and "explicit" in text:
                break
        to(app_tab)
        s = summarize(text, host)
        s["label"] = label
        try:
            s["frames"] = js(FRAMES)
            s["wasm_page"] = js(WASM)
        except Exception:  # noqa: BLE001 — a snapshot is still worth printing
            pass
        snaps.append(s)
        ours = sum(v for k, v in s["processes"].items() if "containers.internal" in k or host.split(":")[0] in k)
        print(f"  {label:<28} resident total {s['resident_total']:8.1f} MB · our content process {ours:7.1f} MB · "
              f"frames {s.get('frames')} · page wasm {(s.get('wasm_page') or 0) / 1048576:6.1f} MiB", flush=True)
        return s

    try:
        wd(base, "POST", S + "/url", {"url": url})
        app_tab = wd(base, "GET", S + "/window")["value"]
        mem_tab = wd(base, "POST", S + "/window/new", {"type": "tab"})["value"]["handle"]
        to(app_tab)
        for _ in range(90):
            if js(BOOT) == "booted":
                break
            time.sleep(1)
        js(SPAWN, ["System Monitor"])
        time.sleep(3)
        snapshot("boot")
        js(SPAWN, ["Apps"])
        cards = None
        for _ in range(60):
            cards = js(CARDS)
            if cards:
                break
            time.sleep(1)
        print(f"  cards: {cards}", flush=True)
        order = [(i, n) for i, n in enumerate(cards or [])] * int(opt.get("repeat", "1"))
        for i, name in order:
            if only and not any(o in name.lower() for o in only):
                continue
            js(CLICK, [i])
            time.sleep(settle)
            snapshot(f"open  {name}")
            js(BACK)
            time.sleep(3)
            snapshot(f"back  {name}")
        if "reload" in opt:
            wd(base, "POST", S + "/refresh", {})
            for _ in range(90):
                if js(BOOT) == "booted":
                    break
                time.sleep(1)
            js(SPAWN, ["System Monitor"])
            time.sleep(5)
            snapshot("reloaded")
        print(f"  windows closed: {js(CLOSE_ALL)}", flush=True)
        time.sleep(5)
        snapshot("all windows closed")
        snapshot("after minimize (GC+CC)", minimize=True)
    finally:
        wd(base, "DELETE", S)
    with open(opt.get("out", "/tmp/ebr-mem/apps-snapshots.json"), "w") as f:
        json.dump(snaps, f, indent=1)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
