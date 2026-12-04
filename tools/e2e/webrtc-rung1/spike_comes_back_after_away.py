#!/usr/bin/env python3
"""THE OTHER PERSON CAME BACK — a chat reconnects with nobody pressing Reconnect.

The operator's report, 12-03 (j): a phone chatting with the desktop went to the
background; when it came back, *both* sides needed Reconnect pressed. Since
`B-272` a peer is tried only inside a two-minute window, and a dropped link gets
one. A side that stays away longer than that comes back to a counterpart that has
stopped trying, and its own window (or its reload's) meets nobody.

The rule this gates: after a working link drops, the side that stayed **keeps
listening** — one ordinary attempt every `LISTEN_EVERY` (90 s), for
`LISTEN_FOR` (30 min) — so any two-minute window the returning side opens
contains one of its attempts.

Two browsers chat both ways (the link is real). B navigates away — its
`RTCPeerConnection` closes, A notices in about half a second — and stays away
`AWAY_S`, longer than A's drop window. B comes back to the app (its restored chat
opens one window, `cfd9e96f`) and sends. **PASS = A receives it within
`BACK_BUDGET_S`, and no Reconnect was pressed on either side.**

RED before the listener (A has stopped trying when B returns); the control run is
recorded in `B-275`.

Same rig and preconditions as `spike_chat_over_webrtc.py` (whose helpers this
imports): `SPIKE=spike_comes_back_after_away.py SPIKE_ARGS="" bash
tools/e2e/webrtc-rung1/rung1_repro.sh`, or `make e2e-webrtc-comes-back`.
"""
import os, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import spike_chat_over_webrtc as c  # noqa: E402  (helpers + the two sessions' bases)

AWAY_S = int(os.environ.get("AWAY_S", "200"))          # > 120 s drop window
BACK_BUDGET_S = int(os.environ.get("BACK_BUDGET_S", "150"))  # one 90 s listen period + a 15 s attempt + slack


def mark_departure(why):
    """The rig's §11.5 split (B-135 §3): the node-log line count at the first
    deliberate cut, so the one-establishment deposit bound is asserted on the
    first connection and the re-reach after the cut is printed, not bounded."""
    mark, log = os.environ.get("RIG_DEPART_MARK"), os.environ.get("RTC_NODE_LOG")
    if not (mark and log) or os.path.exists(mark):
        return
    try:
        with open(log, "rb") as f:
            n = sum(1 for _ in f)
        with open(mark, "w") as f:
            f.write(str(n))
        print(f"  [rig] first deliberate cut ({why}) at node-log line {n}")
    except OSError:
        pass


def chat_url(node_peer):
    worker = "worker=1&" if c.MODE == "worker" else ""
    return (f"{c.APP}/?{worker}webrtc_node={c.NODE_WS}&webrtc_node_peer={node_peer}"
            f"&webrtc_enable=1&log=trace")


def wait_msg(base, sid, needle, budget_s, label):
    for i in range(budget_s):
        time.sleep(1)
        msgs = c.ex(base, sid, c.MESSAGES) or ""
        if needle in msgs:
            print(f"  {label} received it at t={i+1}s")
            return True
        if i % 15 == 14:
            print(f"  t={i+1}s {label} messages: {msgs[-160:]!r}")
    return False


def main():
    node_peer = sys.argv[1]
    print(f"MODE={c.MODE}  AWAY_S={AWAY_S}  BACK_BUDGET_S={BACK_BUDGET_S}")
    sa = c.new_session(c.A_BASE, node_peer); sb = c.new_session(c.B_BASE, node_peer)
    try:
        if not (c.wait_boot(c.A_BASE, sa, "A") and c.wait_boot(c.B_BASE, sb, "B")): return 1
        pa, pb = c.peer_id(c.A_BASE, sa), c.peer_id(c.B_BASE, sb)
        print(f"peer A = {pa}\npeer B = {pb}  (lower id offers: {'A' if pa < pb else 'B'})")

        print("open Chat:", c.ex(c.A_BASE, sa, c.OPEN_CHAT), c.ex(c.B_BASE, sb, c.OPEN_CHAT))
        time.sleep(1.5)
        print("bind A->B:", c.ex(c.A_BASE, sa, c.BIND, [pb]), " bind B->A:", c.ex(c.B_BASE, sb, c.BIND, [pa]))

        # 1. The link is real: one message each way.
        c.ex(c.A_BASE, sa, c.SEND, ["before-away from A"])
        if not wait_msg(c.B_BASE, sb, "before-away from A", 45, "B"):
            print("RESULT: FAIL ❌ (precondition: the first chat never connected)"); return 1
        c.ex(c.B_BASE, sb, c.SEND, ["before-away from B"])
        if not wait_msg(c.A_BASE, sa, "before-away from B", 45, "A"):
            print("RESULT: FAIL ❌ (precondition: B->A never delivered)"); return 1

        # 2. B goes away — longer than A's two-minute drop window.
        mark_departure("B left the app")
        c.rq(c.B_BASE, "POST", f"/session/{sb}/url", {"url": "about:blank"})
        print(f"\nB left the app; away for {AWAY_S}s (no Reconnect anywhere from here on)")
        time.sleep(AWAY_S)

        # 3. B comes back and writes. Its restored Chat opens one window.
        c.rq(c.B_BASE, "POST", f"/session/{sb}/url", {"url": chat_url(node_peer)})
        if not c.wait_boot(c.B_BASE, sb, "B (back)"): return 1
        time.sleep(3)
        print("B's chat after return:", (c.ex(c.B_BASE, sb, c.HEADER) or "")[:160])
        print("B sends:", c.ex(c.B_BASE, sb, c.SEND, ["after-away from B"]))
        back = wait_msg(c.A_BASE, sa, "after-away from B", BACK_BUDGET_S, "A")

        if not back:
            for base, sid, lbl in ((c.A_BASE, sa, "A"), (c.B_BASE, sb, "B")):
                h, n = c.grep(base, sid, ["reach:", "data channel is OPEN", "no live path",
                                          "no one asked", "Timeout", "dropped"])
                print(f"\n[{lbl}] diag ({n} log lines):", {k: v for k, v in h.items() if v})

        print("\n── comes-back-after-away gate ─────────────")
        print(f"   away {AWAY_S}s; after return, B->A delivered without Reconnect: {back}")
        print(f"\nRESULT: {'PASS ✅ the chat came back by itself' if back else 'FAIL ❌'}")
        return 0 if back else 1
    finally:
        c.rq(c.A_BASE, "DELETE", f"/session/{sa}"); c.rq(c.B_BASE, "DELETE", f"/session/{sb}")


if __name__ == "__main__":
    sys.exit(main())
