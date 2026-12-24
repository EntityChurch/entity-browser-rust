#!/usr/bin/env python3
"""The browser half of the Terminal rig (`B-426`, 12-21 (g)); `make e2e-terminal` runs it.

A headless Chrome page (the operator's phone is Chrome) boots our dist/, dials the rig's B, is given
full access, opens the Terminal, types, and reports what the page itself says: the window's
*Keys echo in N ms* line (`data-field="terminal-echo"`, `data-road` pushed|read) and every page log
line about the terminal. The B half is `backend/tests/a_browser_types_into_b.rs`; the two talk
through files in RIG_DIR.

Exit: 0 the echo was pushed · 1 it was read back, or the run failed · 2 inconclusive (no echo line).
"""
import json, os, sys, time, urllib.request

SE = os.environ.get("RIG_SE", "http://localhost:4471")
APP = os.environ.get("RIG_APP", "http://host.containers.internal:8491")
HOST = os.environ.get("RIG_HOST", "host.containers.internal")
DIR = os.environ["RIG_DIR"]
KEYS = int(os.environ.get("RIG_KEYS", "30"))
GAP = float(os.environ.get("RIG_GAP_S", "0.4"))
# A phone's CPU: Chrome's own throttle (DevTools `Emulation.setCPUThrottlingRate`), 1 = this machine.
CPU = float(os.environ.get("RIG_CPU", "1"))
# Page loads before the one that types: each leaves its subscriptions on B (12-21 (g)), as a person
# reloading does.
RELOADS = int(os.environ.get("RIG_RELOADS", "0"))

CAPS = {"capabilities": {"alwaysMatch": {
    "browserName": "chrome",
    "goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"]},
}}}


def rq(method, path, body=None, timeout=60):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(SE + path, data=data, method=method, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def ex(sid, script, args=None):
    return rq("POST", f"/session/{sid}/execute/sync", {"script": script, "args": args or []})["value"]


def file_when(name, within):
    until = time.time() + within
    while time.time() < until:
        try:
            s = open(os.path.join(DIR, name)).read().strip()
            if s:
                return s
        except FileNotFoundError:
            pass
        time.sleep(0.25)
    return None


ROOT = "const l=document.getElementById('dom-layer');const r=l&&(l.shadowRoot||l);"
BOOT = ROOT + "return r&&r.querySelector('button.spawn-btn')?'booted':'no';"
READ_PEER_ID = ROOT + r"""
const w = r && r.querySelector('[data-peer-id]');
if (w && w.getAttribute('data-peer-id')) return w.getAttribute('data-peer-id');
const B58 = '[1-9A-HJ-NP-Za-km-z]{40,}';
const re = new RegExp('\\/(' + B58 + ')\\/app\\/entity-browser\\/');
const log = window.__entity_browser_log || [];
for (let i = 0; i < log.length; i++) { const m = JSON.stringify(log[i]).match(re); if (m) return m[1]; }
return null;
"""
OPEN_TERMINAL = ROOT + r"""
for (const b of r.querySelectorAll('button.spawn-btn')) { if (b.textContent.trim().endsWith('Terminal')) { b.click(); return 'clicked'; } }
return 'no Terminal button among ' + r.querySelectorAll('button.spawn-btn').length;
"""
OPEN_SHELL = ROOT + r"""
for (const b of r.querySelectorAll('button')) { if (b.textContent.trim() === 'Open a shell') { b.click(); return 'clicked'; } }
return null;
"""
STATE = ROOT + r"""
const m = r.querySelector('[data-state]'); const e = r.querySelector('[data-field="terminal-echo"]');
return {state: m && m.getAttribute('data-state'), echo: e && e.textContent, road: e && e.getAttribute('data-road')};
"""
TEXTAREA = ROOT + "return r.querySelector('.xterm-helper-textarea');"
SCREEN = ROOT + "const s=r.querySelector('.xterm-rows'); return s ? s.textContent : null;"
LOG = r"""
return (window.__entity_browser_log||[]).map(e=>JSON.stringify(e)).filter(l=>/terminal|doorbell|subscri|deliver/i.test(l)).slice(-15);
"""


def main():
    b = json.loads(file_when("b.json", 1500) or "null")
    if not b:
        print("!! the B half never wrote b.json"); return 2
    node = f"ws://{HOST}:{b['port']}"
    print(f"B {b['b']} · the page dials {node} (link {b['link_ms']} ms each way)")
    for _ in range(120):
        try:
            if rq("GET", "/status", timeout=5)["value"].get("ready"):
                break
        except Exception:
            pass
        time.sleep(1)
    sid = rq("POST", "/session", CAPS)["value"]["sessionId"]
    try:
        rq("POST", f"/session/{sid}/timeouts", {"script": 30000})
        if CPU > 1:
            rq("POST", f"/session/{sid}/goog/cdp/execute", {"cmd": "Emulation.setCPUThrottlingRate", "params": {"rate": CPU}})
            print(f"CPU throttled {CPU}x")
        url = f"{APP}/?webrtc_node={urllib.parse.quote(node, safe='')}&webrtc_node_peer={b['b']}&log=debug"
        rq("POST", f"/session/{sid}/url", {"url": url})
        for i in range(90):
            time.sleep(1)
            if ex(sid, BOOT) == "booted":
                print(f"booted in {i + 1} s"); break
        else:
            print("!! the page did not boot"); return 2
        me = None
        for _ in range(60):
            me = ex(sid, READ_PEER_ID)
            if me:
                break
            time.sleep(0.5)
        if not me:
            print("!! the page's peer id is not in its log"); return 2
        print(f"page {me}")
        open(os.path.join(DIR, "browser"), "w").write(me)
        if not file_when("given", 120):
            print("!! B never said it gave full access"); return 2
        print("given full access; opening the Terminal:", ex(sid, OPEN_TERMINAL))
        opened = None
        for i in range(60):
            opened = ex(sid, OPEN_SHELL)
            if opened:
                break
            if i == 20:  # the grant reaches a connected page at its next renew; a reload is a fresh handshake
                print("no shell offered after 20 s; reloading")
                rq("POST", f"/session/{sid}/url", {"url": url})
                time.sleep(8)
                ex(sid, OPEN_TERMINAL)
            time.sleep(1)
        if not opened:
            print("!! no shell was offered"); print("\n".join(ex(sid, LOG) or [])); return 2
        for _ in range(60):
            st = ex(sid, STATE)
            if st and st.get("state") == "running":
                break
            time.sleep(0.5)
        print("state:", ex(sid, STATE))
        for n in range(RELOADS):
            rq("POST", f"/session/{sid}/url", {"url": url})
            for _ in range(60):
                time.sleep(1)
                if ex(sid, BOOT) == "booted":
                    break
            ex(sid, OPEN_TERMINAL)
            for _ in range(60):
                if ex(sid, OPEN_SHELL):
                    break
                time.sleep(1)
            for _ in range(60):
                st = ex(sid, STATE)
                if st and st.get("state") == "running":
                    break
                time.sleep(0.5)
            print(f"reload {n + 1}: {ex(sid, STATE)}")
        time.sleep(2)
        area = ex(sid, TEXTAREA)
        eid = area and next(iter(area.values()))
        if not eid:
            print("!! no xterm textarea"); return 2
        for _ in range(KEYS):
            rq("POST", f"/session/{sid}/element/{eid}/value", {"text": "x"})
            time.sleep(GAP)
        time.sleep(2)
        st = ex(sid, STATE)
        print("after", KEYS, "keys:", st)
        screen = ex(sid, SCREEN) or ""
        print("screen holds", screen.count("x"), "x of", KEYS)
        print("--- the page's log, terminal lines (last 60)")
        print("\n".join(ex(sid, LOG) or []))
        rq("POST", f"/session/{sid}/element/{eid}/value", {"text": "\u0015"})
        if not st or not st.get("echo"):
            return 2
        return 0 if st.get("road") == "pushed" else 1
    finally:
        open(os.path.join(DIR, "done"), "w").write("done")
        try:
            rq("DELETE", f"/session/{sid}")
        except Exception:
            pass


if __name__ == "__main__":
    import urllib.parse
    sys.exit(main())
