#!/usr/bin/env python3
"""A PHONE BACK FROM THE BACKGROUND — the reconnect is fast, and nobody shows a dead link as connected.

The operator's phone test, 12-04 (`B-277`): a phone that went to the background
came back to a chat that said *connected* over a dead link for 10–30 s, and the
real reconnect took 10–45 s. Three causes in our code: `Disconnected` was not
terminal for the transport (only `Failed`, ~30 s later), the side that stayed
listened 20 s out of every 90, and the keeper slowed to one try per ~30 s.

**`podman pause` is the phone in a pocket**, closer than `spike_comes_back_after_away`'s
navigation: B's whole browser is frozen — no frames, no timers, no ICE — and its
`RTCPeerConnection` is NOT closed, so A sees the far side go silent (ICE consent
freshness → `disconnected`), and B wakes holding a link it still believes in.
⚠ Still not a real phone: no OS network teardown, no radio.

Three gates, budgets env-overridable:
1. **A notices** — A's Chat header leaves *Connected* within `NOTICE_BUDGET_S`
   of the pause. RED before: A waited for `failed` (~30 s).
2. **B → A delivered** within `BACK_BUDGET_S` of the unpause, no Reconnect
   pressed. RED before: A listened 20 s per 90 s, so it hit only on a lucky
   phase — `AWAY_S` is past A's 2-minute drop window to land in that phase.
   This also bounds how long B can show a dead link as *Connected*; what B's
   header said is printed per second, for the record.
3. **A → B delivered** too — the link is whole, not half.

Same rig as `spike_chat_over_webrtc.py` (helpers imported):
`SPIKE=spike_comes_back_after_pause.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh`,
or `make e2e-webrtc-pause`.
"""
import os, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import spike_chat_over_webrtc as c  # noqa: E402
from spike_comes_back_after_away import mark_departure  # noqa: E402  (the rig's §11.5 split)

AWAY_S = int(os.environ.get("AWAY_S", "150"))              # > A's 120 s drop window
NOTICE_BUDGET_S = float(os.environ.get("NOTICE_BUDGET_S", "12"))
BACK_BUDGET_S = float(os.environ.get("BACK_BUDGET_S", "8"))
CTR_B = os.environ.get("CTR_B", "")
# FREEZE=container (default): `podman pause` — B's whole browser stops, network
# included. FREEZE=page: B's page main thread is held busy for AWAY_S by a
# script — its JS gets no turn (no frames, timers or message handling) while
# Firefox's networking (ICE, the data channel transport) keeps running.
# AUDIT-2026-12-04-c: the operator's phone did the second — the link stayed
# alive under a page that was not running.
FREEZE = os.environ.get("FREEZE", "container").strip().lower()
_busy = None
# ROLE: which §6.5 role the FROZEN side (B) holds. `offers` = B is the lower id
# (the operator's phone on 12-04 (b), the order that deadlocked); `answers` = B
# is the higher id; unset = whatever the ids fall to. A fresh WebDriver session
# is a fresh profile, so B is re-created until the order matches.
ROLE = os.environ.get("ROLE", "").strip().lower()
# After the wake the link must be WHOLE: both chips read Connected within
# WHOLE_BUDGET_S, and the two never disagree (one Connected, the other not)
# for more than SPLIT_BUDGET_S. Chat delivery alone cannot see a half-open
# link — the trusting side's polls carry both directions over it (run 4,
# 12-04 (c): "delivered" both ways in 0.5 s while A sat on Reconnect).
WHOLE_BUDGET_S = float(os.environ.get("WHOLE_BUDGET_S", "10"))
SPLIT_BUDGET_S = float(os.environ.get("SPLIT_BUDGET_S", "10"))
WATCH_S = float(os.environ.get("WATCH_S", "30"))
# NO_CHAT=1: connect over Chat, then CLOSE both Chat windows before the freeze, so
# the link is idle (no 5 Hz poll keeps a request in flight) and each side's state
# is read from its Peer Connections row. Message delivery is not checked; the
# gate is the chips alone. The case a person with no chat open is in.
NO_CHAT = os.environ.get("NO_CHAT", "") == "1"


def _hold_page_busy(sid, seconds):
    c.rq(c.B_BASE, "POST", f"/session/{sid}/timeouts", {"script": int((seconds + 60) * 1000)})
    script = f"const t=Date.now(); while(Date.now()-t<{int(seconds * 1000)}){{}} return 'released';"
    try:
        r = c.rq(c.B_BASE, "POST", f"/session/{sid}/execute/sync", {"script": script, "args": []},
                 timeout=seconds + 90)
        print(f"  [freeze=page] B's page released: {r.get('value') if isinstance(r, dict) else r}")
    except Exception as e:  # noqa: BLE001 — reported, the measurement continues
        print(f"  [freeze=page] busy script ended with {e!r}")


# Chat's reachability row — the chip a person reads (same selector as
# `spike_peer_vanishes.py`, asserted on the rendered row, not a log line).
REACH = r"""
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
for(const sec of r.querySelectorAll('section.window')){
  const h=sec.querySelector('header h3');
  if(h&&h.textContent.trim()==='Chat'){
    const row=sec.querySelector("[data-field='chat-reachability']");
    if(!row)return '(no-reach-row)';
    return (row.textContent||'').trim()||'(empty-reach)';
  }
}
return '(no-chat-window)';
"""


# Wipe this origin's storage (IDB, localStorage, caches) — a peer id lives in IDB
# and survives a new WebDriver session in the same container.
WIPE = r"""
const done=arguments[arguments.length-1];
(async()=>{try{localStorage.clear();sessionStorage.clear();}catch(e){}
 try{for(const k of await caches.keys())await caches.delete(k);}catch(e){}
 const dbs=(await indexedDB.databases()).map(d=>d.name);
 await Promise.all(dbs.map(n=>new Promise(r=>{const q=indexedDB.deleteDatabase(n);
   q.onsuccess=q.onerror=q.onblocked=()=>r();})));
 done('wiped '+dbs.length);})().catch(e=>done('wipe failed '+e));
"""


CLOSE_CHAT = r"""
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
for(const sec of r.querySelectorAll('section.window')){
  const h=sec.querySelector('header h3');
  if(h&&h.textContent.trim()==='Chat'){const b=sec.querySelector('button.close');
    if(b){b.click();return 'closed';}return 'no-close-button';}}
return 'no-chat-window';
"""

# The Peer Connections row that names `pid`, as text — its status chip is in it.
PC_ROW = r"""
const [pid]=arguments;
const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;
for(const sec of r.querySelectorAll('section.window')){
  if(sec.getAttribute('data-window-type')==='Peer Connections'){
    for(const tr of sec.querySelectorAll('tr')){
      if((tr.textContent||'').includes(pid))return (tr.textContent||'').trim();}
    return '(no-row) '+(sec.textContent||'').replace(/\s+/g,' ').slice(0,600);}}
return '(no-peers-window)';
"""


def opens(base, sid):
    h, _ = c.grep(base, sid, ["data channel is OPEN"])
    return h.get("data channel is OPEN", 0)


def chip(base, sid, other):
    """What this side shows for `other`: Chat's row, or (NO_CHAT) the Peer
    Connections row."""
    if NO_CHAT:
        return c.ex(base, sid, PC_ROW, [other])
    return c.ex(base, sid, REACH)


def connected(row):
    """*Connected* only — *Connecting* and *Offline* are not."""
    return "Connected" in (row or "")


def freeze(verb, sid=None):
    """`pause` / `unpause` B, by FREEZE's mode."""
    global _busy
    if FREEZE == "page":
        import threading
        if verb == "pause":
            _busy = threading.Thread(target=_hold_page_busy, args=(sid, AWAY_S), daemon=True)
            _busy.start()
            return True
        if _busy is not None:
            _busy.join(timeout=AWAY_S + 120)
        return True
    return podman(verb)


def podman(verb):
    r = subprocess.run(["podman", verb, CTR_B], capture_output=True, text=True)
    if r.returncode != 0:
        print(f"podman {verb} {CTR_B} failed: {r.stderr.strip()}")
    return r.returncode == 0


def wait_until(pred, budget_s, step=0.25):
    """Seconds until `pred()` holds, or None past `budget_s`."""
    t0 = time.monotonic()
    while time.monotonic() - t0 <= budget_s:
        if pred():
            return time.monotonic() - t0
        time.sleep(step)
    return None


def main():
    node_peer = sys.argv[1]
    if not CTR_B:
        print("RESULT: FAIL ❌ (CTR_B unset — run under rung1_repro.sh)"); return 1
    print(f"FREEZE={FREEZE}  MODE={c.MODE}  AWAY_S={AWAY_S}  budgets: notice {NOTICE_BUDGET_S}s · "
          f"back {BACK_BUDGET_S}s")
    sa = c.new_session(c.A_BASE, node_peer); sb = c.new_session(c.B_BASE, node_peer)
    paused = False
    try:
        if not (c.wait_boot(c.A_BASE, sa, "A") and c.wait_boot(c.B_BASE, sb, "B")): return 1
        pa, pb = c.peer_id(c.A_BASE, sa), c.peer_id(c.B_BASE, sb)
        if ROLE in ("offers", "answers"):
            def reroll(base, sid, label):
                # Wipe off-app (a 404 page on the origin: the app holds no IDB
                # connection there), then a fresh session boots a fresh id.
                c.rq(base, "POST", f"/session/{sid}/url", {"url": c.APP + "/__wipe__"})
                c.rq(base, "POST", f"/session/{sid}/execute/async", {"script": WIPE, "args": []})
                c.rq(base, "DELETE", f"/session/{sid}")
                sid = c.new_session(base, node_peer)
                if not c.wait_boot(base, sid, f"{label} (re-rolled for ROLE)"):
                    return sid, None
                return sid, c.peer_id(base, sid)
            for i in range(24):
                if (pb < pa) == (ROLE == "offers"):
                    break
                # Alternate: one side's id may sit at an extreme of the space.
                if i % 2 == 0:
                    sb, pb = reroll(c.B_BASE, sb, "B")
                else:
                    sa, pa = reroll(c.A_BASE, sa, "A")
                if not (pa and pb):
                    return 1
                print(f"  re-roll {i + 1}: A={pa[:10]}… B={pb[:10]}…")
            if (pb < pa) != (ROLE == "offers"):
                print(f"RESULT: FAIL ❌ (could not get ROLE={ROLE} in 24 tries)"); return 1
        print(f"peer A = {pa}\npeer B = {pb}  (lower id offers: {'A' if pa < pb else 'B'})")
        print("open Chat:", c.ex(c.A_BASE, sa, c.OPEN_CHAT), c.ex(c.B_BASE, sb, c.OPEN_CHAT))
        time.sleep(1.5)
        print("bind A->B:", c.ex(c.A_BASE, sa, c.BIND, [pb]), " bind B->A:", c.ex(c.B_BASE, sb, c.BIND, [pa]))

        def got(base, sid, needle):
            return needle in (c.ex(base, sid, c.MESSAGES) or "")

        # 0. The link is real: one message each way.
        c.ex(c.A_BASE, sa, c.SEND, ["before from A"])
        if wait_until(lambda: got(c.B_BASE, sb, "before from A"), 45, 1) is None:
            print("RESULT: FAIL ❌ (precondition: the first chat never connected)"); return 1
        c.ex(c.B_BASE, sb, c.SEND, ["before from B"])
        if wait_until(lambda: got(c.A_BASE, sa, "before from B"), 45, 1) is None:
            print("RESULT: FAIL ❌ (precondition: B->A never delivered)"); return 1
        # Anti-vacuity: an A that never said Connected, or a selector that
        # reads nothing, would "notice" at once. The premise first.
        if wait_until(lambda: connected(c.ex(c.A_BASE, sa, REACH)), 30, 1) is None:
            print("RESULT: FAIL ❌ (precondition: A's Chat never read Connected:",
                  c.ex(c.A_BASE, sa, REACH), ")"); return 1
        print("A's chat before:", c.ex(c.A_BASE, sa, REACH))
        opens0 = None
        if NO_CHAT:
            # Nothing on screen shows a chat-met peer once Chat is closed (Peer
            # Connections lists only its registry, which a pasted id never
            # enters — a finding of its own). So this mode measures the fact
            # behind the chip: a NEW data channel opening on both sides after
            # the wake, which happens only if both learned the old one is gone.
            print("close Chat:", c.ex(c.A_BASE, sa, CLOSE_CHAT), c.ex(c.B_BASE, sb, CLOSE_CHAT))
            time.sleep(3)
            opens0 = (opens(c.A_BASE, sa), opens(c.B_BASE, sb))
            print(f"data-channel opens before the freeze: A {opens0[0]}, B {opens0[1]}")

        # 1. B goes to the background: frozen, its connection NOT closed.
        # The §11.5 one-establishment deposit bound covers the FIRST connection;
        # from here A listens back to back (~4 deposits per 15 s attempt while
        # it offers), which is the designed cost, printed not bounded.
        mark_departure("B paused")
        if not freeze("pause", sb): return 1
        paused = True
        t_pause = time.monotonic()
        print(f"\nB paused (frozen browser). Watching A's chat header…")
        notice = None
        if not NO_CHAT:
            notice = wait_until(lambda: not connected(chip(c.A_BASE, sa, pb)), max(NOTICE_BUDGET_S, 45))
            print(f"  A left 'Connected' after: {notice if notice is None else round(notice, 1)} s")
            print("  A's state now:", chip(c.A_BASE, sa, pb)[:120])
        rest = AWAY_S - (time.monotonic() - t_pause)
        if rest > 0:
            print(f"  B stays away {round(rest)} s more (total {AWAY_S} s)")
            time.sleep(rest)

        # 2. B comes back — the same page, holding the link it went away with.
        if not freeze("unpause"): return 1
        paused = False
        t_back = time.monotonic()
        print("\nB unpaused.")
        if not NO_CHAT:
            c.ex(c.B_BASE, sb, c.SEND, ["after from B"])
        # From the wake: B->A delivery, and BOTH chips once a second, in one loop —
        # the half-open window IS the first seconds after the wake.
        t_back_s, timeline, last = None, [], -1
        t_whole, split, split_run = None, 0, 0
        if NO_CHAT:
            while time.monotonic() - t_back <= max(WATCH_S, 120):
                el = time.monotonic() - t_back
                oa, ob = opens(c.A_BASE, sa), opens(c.B_BASE, sb)
                timeline.append(f"{oa - opens0[0]}/{ob - opens0[1]}")
                if oa > opens0[0] and ob > opens0[1]:
                    t_whole = el
                    break
                time.sleep(1)
            print("  new data channels A/B per second after the wake:", " ".join(timeline[:120]))
            # Survived is legitimate too: with nothing in flight and the
            # answerer's keepalive gated until the dialer pings, nobody may have
            # given up — then the old link is whole and nothing is half-open.
            gave = {lbl: c.grep(base, sid, ["link: this side gave up"])[0].get("link: this side gave up", 0)
                    for base, sid, lbl in ((c.A_BASE, sa, "A"), (c.B_BASE, sb, "B"))}
            print(f"  gave up on the link: A {gave['A']}, B {gave['B']}")
            if t_whole is None and gave["A"] == 0 and gave["B"] == 0:
                print("  ⇒ the link SURVIVED (nobody gave up) — whole by construction. ⚠ A showed"
                      " Connected through the whole freeze: no traffic, no check (K-80)")
                t_whole = 0.0
        while not NO_CHAT and time.monotonic() - t_back <= max(BACK_BUDGET_S, WATCH_S, 120):
            el = time.monotonic() - t_back
            if int(el) != last:
                last = int(el)
                ca = connected(chip(c.A_BASE, sa, pb)); cb = connected(chip(c.B_BASE, sb, pa))
                timeline.append(f"{'A' if ca else 'a'}{'B' if cb else 'b'}")
                if ca != cb:
                    split_run += 1; split = max(split, split_run)
                else:
                    split_run = 0
                if ca and cb and t_whole is None:
                    t_whole = el
            if t_back_s is None and not NO_CHAT and got(c.A_BASE, sa, "after from B"):
                t_back_s = time.monotonic() - t_back
            # Watch the full WATCH_S from the wake, not just until the first
            # whole second: a re-split later (closing the new link) must be seen.
            if (t_back_s is not None or NO_CHAT) and t_whole is not None and el >= max(WATCH_S, t_whole + 5):
                break
            time.sleep(0.25)
        print("  both chips per second after the wake (CAPS = Connected):", " ".join(timeline[:90]))
        print(f"  B->A delivered after: {None if t_back_s is None else round(t_back_s, 1)} s")
        print(f"  both Connected after: {None if t_whole is None else round(t_whole, 1)} s;"
              f" longest one-sided Connected: ~{split} s")

        a_to_b = None
        if not NO_CHAT:
            c.ex(c.A_BASE, sa, c.SEND, ["after from A"])
            a_to_b = wait_until(lambda: got(c.B_BASE, sb, "after from A"), 30, 0.5)
        print(f"  A->B delivered after: {None if a_to_b is None else round(a_to_b, 1)} s")


        if True:
            for base, sid, lbl in ((c.A_BASE, sa, "A"), (c.B_BASE, sb, "B")):
                h, n = c.grep(base, sid, ["reach:", "data channel is OPEN", "no live path",
                                          "transport is over", "INCOMPLETE", "dropped",
                                          "no pending waiter", "keepalive", "demot"])
                print(f"\n[{lbl}] diag ({n} log lines):", {k: v for k, v in h.items() if v})

        ok_notice = notice is not None and notice <= NOTICE_BUDGET_S
        ok_back = NO_CHAT or (t_back_s is not None and t_back_s <= BACK_BUDGET_S)
        ok_ab = NO_CHAT or a_to_b is not None
        ok_whole = t_whole is not None and t_whole <= WHOLE_BUDGET_S
        ok_split = split <= SPLIT_BUDGET_S
        print("\n── comes-back-after-pause gate ────────────")
        print(f"   A left 'Connected' within {NOTICE_BUDGET_S}s of the pause: {ok_notice}  ({notice})")
        print(f"   B->A within {BACK_BUDGET_S}s of the unpause: {ok_back}  ({t_back_s})")
        print(f"   A->B after: {ok_ab}  ({a_to_b})")
        print(f"   both sides Connected within {WHOLE_BUDGET_S}s of the wake: {ok_whole}  ({t_whole})")
        print(f"   one side Connected while the other is not, at most {SPLIT_BUDGET_S}s: {ok_split}  ({split})")
        # Under FREEZE=page the network is up, so A can only notice by a request
        # timing out (30 s, the kernel's) — the notice budget is the container
        # mode's; page mode reports it and gates on the link being whole.
        ok = ok_back and ok_ab and ok_whole and ok_split and (ok_notice or FREEZE == "page")
        print(f"\nRESULT: {'PASS ✅ a phone back from the background reconnects fast' if ok else 'FAIL ❌'}")
        return 0 if ok else 1
    finally:
        if paused and FREEZE != "page":
            podman("unpause")
        c.rq(c.A_BASE, "DELETE", f"/session/{sa}"); c.rq(c.B_BASE, "DELETE", f"/session/{sb}")


if __name__ == "__main__":
    sys.exit(main())
