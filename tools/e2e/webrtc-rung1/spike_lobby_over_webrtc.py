#!/usr/bin/env python3
"""THE LOBBY ROOM IN THREE REAL BROWSERS — CHAT-LOBBY-LINE over WebRTC (`B-415`, `B-419`).

Every lobby gate before this one ran on memory transports inside one process
(`entity-sdk-chat`'s `the_lobby_room_travels`). This one runs the shipped app in
three Firefoxes on the rig's shared bridge, with a host-run signaling node:

  1. A and B bind a 1:1 chat to each other, and B and C do. Those are the only
     links: **A and C are never introduced**, and the run asserts no data channel
     ever opened between them.
  2. The app's lobby default (`shell::app::lobby_room`) joins the lobby room on
     each, grants it to that browser's connections and follows each of them.
  3. Each opens a fresh Chat window and picks the *Lobby room*.
  4. A says something. B shows it (B follows A), and **C shows it, from B**.
     Then C says something and A shows it, the other way along the line.

What step 4 at C proves beyond delivery: a holder keeps only an entry it can
attribute to its author (CHAT §6a.3 step 3, `lobby::catch_up`), so C showing A's
message means C fetched A's signature FROM B, at A's pointer, and checked it, in
a browser. An unsigned message never reaches C.

Preconditions are `rung1_repro.sh`'s with `RTC_THIRD=1` (rtc-a/b/c on the shared
bridge, dist and node on the host). arg1 is the node peer id. Direct arm only:
the Direct arm's log names the peer a channel opened to, which the A–C negative
reads.
"""
import json, os, sys, time, urllib.request

A_BASE = os.environ.get("RTC_A_BASE", "http://localhost:4446")
B_BASE = os.environ.get("RTC_B_BASE", "http://localhost:4447")
C_BASE = os.environ.get("RTC_C_BASE", "http://localhost:4448")
APP = os.environ.get("RTC_APP", "http://host.containers.internal:8092")
NODE_WS = os.environ.get("RTC_NODE_WS", "ws://host.containers.internal:4071")
LOBBY_LABEL = "Lobby room"  # i18n `chat.lobby_room`, English

def rq(base, method, path, body=None, timeout=60):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(base + path, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)

CAPS = {"capabilities": {"alwaysMatch": {
    "browserName": "firefox",
    "moz:firefoxOptions": {"args": ["-headless"],
                           "prefs": {"media.peerconnection.ice.obfuscate_host_addresses": False}},
}}}

BOOT = "const l=document.getElementById('dom-layer');const r=l&&(l.shadowRoot||l);return r&&r.querySelector('button.spawn-btn')?'booted':'no';"

READ_PEER_ID = r"""
const log = window.__entity_browser_log || [];
const B58 = '[1-9A-HJ-NP-Za-km-z]{40,}';
const pats = [
  new RegExp('establisher confirmed on the primary peer = (' + B58 + ')'),
  new RegExp('tree change path = \\/(' + B58 + ')\\/'),
];
for (const re of pats) for (let i=log.length-1;i>=0;i--){const m=JSON.stringify(log[i]).match(re);if(m)return m[1];}
return null;
"""

# Every action is on the NEWEST Chat window: B holds two 1:1 windows and then a lobby one. The window
# area PREPENDS a spawn (`shell::dom`), so the newest is the first in document order.
NEWEST_CHAT = r"""
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
const ws=[...r.querySelectorAll('section.window')].filter(s=>s.getAttribute('data-window-type')==='Chat');
const sec=ws.length?ws[0]:null;
"""

OPEN_CHAT = r"""
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
const before=[...r.querySelectorAll('section.window')].filter(s=>s.getAttribute('data-window-type')==='Chat').length;
for(const b of r.querySelectorAll('button.spawn-btn')){if(b.textContent.trim()==='+ Chat'){b.click();return before;}}
return -1;
"""

CHAT_COUNT = r"""
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
return [...r.querySelectorAll('section.window')].filter(s=>s.getAttribute('data-window-type')==='Chat').length;
"""

BIND = NEWEST_CHAT + r"""
const [pid]=arguments;
if(!sec)return 'no-chat-window';
const inp=sec.querySelector("[data-field='chat-start-peer']");
if(!inp)return 'no-bind-input';
inp.focus();inp.value=pid;
inp.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
return 'bound';
"""

ROOMS = NEWEST_CHAT + r"""
if(!sec)return null;
const bar=sec.querySelector("[data-field='chat-rooms']");
return bar?[...bar.querySelectorAll('button[data-room]')].map(b=>b.textContent.trim()):[];
"""

OPEN_LOBBY = NEWEST_CHAT + r"""
const [label]=arguments;
if(!sec)return 'no-chat-window';
for(const b of sec.querySelectorAll("[data-field='chat-rooms'] button[data-room]")){
  if(b.textContent.trim()===label){b.click();return 'opened';}}
return 'no-lobby-button';
"""

SEND = NEWEST_CHAT + r"""
const [text]=arguments;
if(!sec)return 'no-chat-window';
const inp=sec.querySelector("[data-field='chat-compose']");
if(!inp)return 'no-compose';
inp.focus();inp.value=text;
inp.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true}));
return 'sent';
"""

MESSAGES = NEWEST_CHAT + r"""
if(!sec)return '(no-chat-window)';
const list=sec.querySelector("[data-field='chat-messages']");
return list?list.textContent:'(no-list)';
"""

def new_session(base, node_peer):
    sid = rq(base, "POST", "/session", CAPS)["value"]["sessionId"]
    rq(base, "POST", f"/session/{sid}/timeouts", {"script": 30000})
    url = f"{APP}/?webrtc_node={NODE_WS}&webrtc_node_peer={node_peer}&webrtc_enable=1&log=trace&chat-by-id=1"
    rq(base, "POST", f"/session/{sid}/url", {"url": url})
    return sid

def ex(base, sid, script, args=None):
    return rq(base, "POST", f"/session/{sid}/execute/sync", {"script": script, "args": args or []})["value"]

def log_lines(base, sid):
    return ex(base, sid, "return (window.__entity_browser_log||[]).map(e=>JSON.stringify(e))") or []

def opened_to(base, sid, pid):
    """How many times this browser's log says a data channel OPENED to `pid`."""
    return sum(1 for l in log_lines(base, sid) if "data channel is OPEN to" in l and pid in l)

def wait(what, fn, secs, every=5):
    for i in range(secs):
        v = fn()
        if v:
            print(f"  {what}: yes at t={i+1}s")
            return v
        if i % every == every - 1:
            print(f"  t={i+1}s {what}: not yet")
        time.sleep(1)
    print(f"  {what}: NO after {secs}s")
    return None

def open_chat(base, sid):
    before = ex(base, sid, OPEN_CHAT)
    assert before >= 0, "no + Chat button"
    return wait("a new Chat window", lambda: ex(base, sid, CHAT_COUNT) > before, 15)

def main():
    node_peer = sys.argv[1]
    print(f"signaling node: {node_peer}\napp: {APP}  node_ws: {NODE_WS}")
    who = {"A": A_BASE, "B": B_BASE, "C": C_BASE}
    sid = {k: new_session(b, node_peer) for k, b in who.items()}
    try:
        for k in "ABC":
            if not wait(f"{k} booted", lambda k=k: ex(who[k], sid[k], BOOT) == "booted", 60, every=10):
                return 1
        pid = {}
        for k in "ABC":
            pid[k] = wait(f"{k}'s peer id", lambda k=k: ex(who[k], sid[k], READ_PEER_ID), 20)
            print(f"  peer {k} = {pid[k]}")
        assert all(pid.values()) and len(set(pid.values())) == 3, "three distinct peer ids required"

        # ── The line: A–B and B–C. Both directions of each bind back to back (glare wants symmetry).
        def link(x, y):
            open_chat(who[x], sid[x]); open_chat(who[y], sid[y])
            print(f"bind {x}->{y}:", ex(who[x], sid[x], BIND, [pid[y]]),
                  f" bind {y}->{x}:", ex(who[y], sid[y], BIND, [pid[x]]))
            return wait(f"a channel {x}<->{y}",
                        lambda: opened_to(who[x], sid[x], pid[y]) and opened_to(who[y], sid[y], pid[x]), 45)
        ab = link("A", "B")
        bc = link("B", "C")

        # ── The lobby room, in a fresh Chat window on each: listed once the default has joined it.
        for k in "ABC":
            open_chat(who[k], sid[k])
            rooms = wait(f"{k} lists the lobby room",
                         lambda k=k: LOBBY_LABEL in (ex(who[k], sid[k], ROOMS) or []), 60, every=10)
            print(f"  {k} rooms: {ex(who[k], sid[k], ROOMS)}")
            if not rooms:
                return 1
            print(f"  {k} opens it:", ex(who[k], sid[k], OPEN_LOBBY, [LOBBY_LABEL]))
        time.sleep(3)

        said_a, said_c = "lobby: hello from A", "lobby: and back from C"
        print("\nA says:", ex(A_BASE, sid["A"], SEND, [said_a]))
        b_got = wait("B shows A's message", lambda: said_a in (ex(B_BASE, sid["B"], MESSAGES) or ""), 90, every=10)
        c_got = wait("C shows A's message (from B)", lambda: said_a in (ex(C_BASE, sid["C"], MESSAGES) or ""), 120, every=10)
        print("\nC says:", ex(C_BASE, sid["C"], SEND, [said_c]))
        a_got = wait("A shows C's message (from B)", lambda: said_c in (ex(A_BASE, sid["A"], MESSAGES) or ""), 120, every=10)

        # ── The negative that makes C's copy mean *forwarded*: A and C never opened a channel.
        a_to_c, c_to_a = opened_to(A_BASE, sid["A"], pid["C"]), opened_to(C_BASE, sid["C"], pid["A"])
        never_met = a_to_c == 0 and c_to_a == 0

        if not (b_got and c_got and a_got):
            dump = os.environ.get("RTC_LOG_DIR")
            if dump:
                os.makedirs(dump, exist_ok=True)
                for k in "ABC":
                    with open(os.path.join(dump, f"lobby-{k}.log"), "w") as f:
                        f.write(f"# peer {k} = {pid[k]}\n# " + " ".join(f"{x}={pid[x]}" for x in "ABC") + "\n")
                        f.write("\n".join(log_lines(who[k], sid[k])))
                print(f"  logs written to {dump}/lobby-{{A,B,C}}.log")
            for k in "ABC":
                print(f"\n  final {k} lobby messages: {ex(who[k], sid[k], MESSAGES)!r}")
                hits = {}
                for l in log_lines(who[k], sid[k]):
                    for n in ("lobby", "catch_up", "unattributed", "follow", "403", "signature"):
                        if n in l.lower():
                            hits[n] = hits.get(n, 0) + 1
                print(f"  [{k}] log hits: {hits}")

        print("\n── CHAT-LOBBY-LINE over WebRTC ─────────────────────")
        print(f"   links up: A<->B {bool(ab)}  B<->C {bool(bc)}")
        print(f"   A->B {bool(b_got)}   A->C via B {bool(c_got)}   C->A via B {bool(a_got)}")
        print(f"   A and C never connected: {never_met} (A->C opens {a_to_c}, C->A opens {c_to_a})")
        ok = bool(ab and bc and b_got and c_got and a_got and never_met)
        print(f"\nRESULT: {'PASS ✅ the lobby room travels a line of three browsers' if ok else 'FAIL ❌'}")
        return 0 if ok else 1
    finally:
        for k in "ABC":
            try:
                rq(who[k], "DELETE", f"/session/{sid[k]}")
            except Exception as e:
                print(f"  (session {k} delete: {e})")

if __name__ == "__main__":
    sys.exit(main())
