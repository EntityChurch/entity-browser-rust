#!/usr/bin/env python3
"""MISSED WHILE AWAY — does a surface get back what was written while it was gone,
with nobody writing again? (`B-205`, `AUDIT-2026-12-07-d` §6.)

A MEASUREMENT, not a gate. Every other two-browser spike that crosses an absence
asserts on a write made AFTER the return (`spike_comes_back_after_*`), so each one
proves the link comes back and none proves the data does. This is the missing
cell: the reader is away, **the author writes while it is away**, the reader
returns, and **no one writes again**. Did the write arrive, and how long did it
take?

One run is one cell:

  SURFACE = chat | feed
  CUT     = pause        B (the reader) is `podman pause`d — the link drops, its
                         page keeps its windows (a phone in a pocket)
          | away         B navigates to about:blank and back — the reload cell;
                         its windows are whatever the app restores
          | author-away  A (the author) leaves and comes back, then writes once;
                         B sat with its window open throughout

Also recorded every run (the audit's H4): the kernel's `peer-status write`
traces in B's log, and any `restore-subscriptions` / `maintain-peer` line —
whether a browser's WebRTC link produces the transitions `system/network`'s
on-reconnect continuation subscribes to. The design in the audit's §9 hangs a
catch-up off that trigger only if it exists here.

Output ends in one `CENSUS …` line. Exit 0 = the cell was measured (converged or
not — both are data); 1 = a precondition failed, so the cell measured nothing.

  SURFACE=chat CUT=pause SPIKE=spike_missed_while_away.py SPIKE_ARGS="" \
      bash tools/e2e/webrtc-rung1/rung1_repro.sh
"""
import json, os, re, subprocess, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import spike_chat_over_webrtc as c  # noqa: E402  (chat: URL-provisioned sessions)
import spike_meet_then_chat as meet  # noqa: E402  (feed: the shipped connector path)
import spike_feed_over_webrtc as feed  # noqa: E402
from spike_comes_back_after_away import mark_departure  # noqa: E402  (the rig's §11.5 split)

SURFACE = os.environ.get("SURFACE", "chat").strip().lower()
CUT = os.environ.get("CUT", "pause").strip().lower()
# Longer than keepalive death (3 × (30 + 10) + 10 = 130 s) so a paused side is
# judged gone, and longer than B-272's 120 s try window.
AWAY_S = int(os.environ.get("AWAY_S", "150"))
CONVERGE_BUDGET_S = int(os.environ.get("CONVERGE_BUDGET_S", "300"))
CTR_A = os.environ.get("CTR_A", "")
CTR_B = os.environ.get("CTR_B", "")
MISSED = "missed while away"

if SURFACE not in ("chat", "feed"):
    sys.exit(f"SURFACE={SURFACE!r}: expected chat or feed")
if CUT not in ("pause", "away", "author-away"):
    sys.exit(f"CUT={CUT!r}: expected pause, away or author-away")


def podman(verb, ctr):
    r = subprocess.run(["podman", verb, ctr], capture_output=True, text=True)
    if r.returncode != 0:
        print(f"  podman {verb} {ctr} failed: {r.stderr.strip()}")
    return r.returncode == 0


# ── H4: what the kernel wrote about the other peer ─────────────────────────────

STATUS_RE = re.compile(r"status\W{1,4}([a-z_-]+)")


def h4(base, sid, label):
    """The peer-status transitions and restore lines in this side's log.

    The log is per page, so a reload starts it again: each snapshot says what
    THIS page saw, never a running total.
    """
    lines = meet.log_lines(base, sid)
    statuses = []
    for l in lines:
        if "peer-status write" in l:
            m = STATUS_RE.search(l.split("peer-status write", 1)[-1]) or STATUS_RE.search(l)
            statuses.append(m.group(1) if m else "?")
    restore = sum("restore-subscriptions" in l for l in lines)
    maintain = sum("maintain-peer" in l for l in lines)
    dropped = meet.ex(base, sid, "return window.__entity_browser_log_dropped||0")
    print(f"  [H4 {label}] peer-status writes: {statuses or 'none'}  "
          f"restore-subscriptions lines: {restore}  maintain-peer lines: {maintain}  "
          f"(log lines {len(lines)}, dropped {dropped})")
    return {"statuses": statuses, "restore": restore, "maintain": maintain}


# Sessions to keep alive through a long wait. The grid ends a WebDriver session
# idle for 300 s, and a census wait is longer than that: measured on the first
# feed run, A's session was gone (404) by the end, so the author could have been
# the reason a cell did not converge. A paused side is never in this list.
ALIVE = []


def touch():
    for base, sid in ALIVE:
        try:
            meet.ex(base, sid, "return 1")
        except Exception as e:  # a dead session is reported, never retried
            print(f"  (keepalive: {base} {e})")


def idle(secs):
    t0 = time.monotonic()
    while time.monotonic() - t0 < secs:
        time.sleep(min(30, max(0, secs - (time.monotonic() - t0))))
        touch()


def until(pred, budget_s, every=1.0):
    t0 = time.monotonic(); last = t0
    while time.monotonic() - t0 <= budget_s:
        if pred():
            return round(time.monotonic() - t0, 1)
        time.sleep(every)
        if time.monotonic() - last > 30:
            touch(); last = time.monotonic()
    return None


def close(base, sid):
    try:
        meet.rq(base, "DELETE", f"/session/{sid}")
    except Exception:
        pass


# ── chat ───────────────────────────────────────────────────────────────────────

def chat_url(node_peer):
    worker = "worker=1&" if c.MODE == "worker" else ""
    return (f"{c.APP}/?{worker}webrtc_node={c.NODE_WS}&webrtc_node_peer={node_peer}"
            f"&webrtc_enable=1&log=trace")


def chat_has(base, sid, needle):
    return needle in (c.ex(base, sid, c.MESSAGES) or "")


def run_chat(node_peer):
    sa = c.new_session(c.A_BASE, node_peer); sb = c.new_session(c.B_BASE, node_peer)
    try:
        if not (c.wait_boot(c.A_BASE, sa, "A") and c.wait_boot(c.B_BASE, sb, "B")):
            return None
        pa, pb = c.peer_id(c.A_BASE, sa), c.peer_id(c.B_BASE, sb)
        print(f"peer A = {pa}\npeer B = {pb}")
        print("open Chat:", c.ex(c.A_BASE, sa, c.OPEN_CHAT), c.ex(c.B_BASE, sb, c.OPEN_CHAT))
        time.sleep(1.5)
        print("bind A->B:", c.ex(c.A_BASE, sa, c.BIND, [pb]), " bind B->A:", c.ex(c.B_BASE, sb, c.BIND, [pa]))

        # The link is real before the cut: one message each way.
        c.ex(c.A_BASE, sa, c.SEND, ["before from A"])
        if until(lambda: chat_has(c.B_BASE, sb, "before from A"), 60) is None:
            print("precondition: A->B never delivered"); return None
        c.ex(c.B_BASE, sb, c.SEND, ["before from B"])
        if until(lambda: chat_has(c.A_BASE, sa, "before from B"), 60) is None:
            print("precondition: B->A never delivered"); return None
        before = h4(c.B_BASE, sb, "B before the cut")

        needed_action = None
        mark_departure(f"census {CUT}")
        ALIVE[:] = [(c.A_BASE, sa)] if CUT != "author-away" else [(c.B_BASE, sb)]
        if CUT == "pause":
            if not podman("pause", CTR_B): return None
            print(f"\nB paused; A writes while B is gone; away {AWAY_S}s")
            time.sleep(5)
            print("  A sends:", c.ex(c.A_BASE, sa, c.SEND, [MISSED]))
            idle(max(0, AWAY_S - 5))
            if not podman("unpause", CTR_B): return None
            print("B unpaused — nobody writes from here on")
        elif CUT == "away":
            c.rq(c.B_BASE, "POST", f"/session/{sb}/url", {"url": "about:blank"})
            print(f"\nB left the app; A writes while B is gone; away {AWAY_S}s")
            time.sleep(5)
            print("  A sends:", c.ex(c.A_BASE, sa, c.SEND, [MISSED]))
            idle(max(0, AWAY_S - 5))
            c.rq(c.B_BASE, "POST", f"/session/{sb}/url", {"url": chat_url(node_peer)})
            if not c.wait_boot(c.B_BASE, sb, "B (back)"): return None
            hdr = (c.ex(c.B_BASE, sb, c.HEADER) or "")
            needed_action = "no Chat window restored" if hdr.startswith("(no-chat") else None
            print(f"B back; its Chat after the reload: {hdr[:120]!r} — nobody writes from here on")
        else:  # author-away
            c.rq(c.A_BASE, "POST", f"/session/{sa}/url", {"url": "about:blank"})
            print(f"\nA left the app; away {AWAY_S}s; B sits with its window open")
            idle(AWAY_S)
            c.rq(c.A_BASE, "POST", f"/session/{sa}/url", {"url": chat_url(node_peer)})
            if not c.wait_boot(c.A_BASE, sa, "A (back)"): return None
            time.sleep(3)
            print("  A (back) sends:", c.ex(c.A_BASE, sa, c.SEND, [MISSED]))

        ALIVE[:] = [(c.A_BASE, sa)]
        secs = until(lambda: chat_has(c.B_BASE, sb, MISSED), CONVERGE_BUDGET_S)
        print(f"  B shows the missed message: {secs is not None}  after {secs}s")
        after = h4(c.B_BASE, sb, "B after the return")
        h4(c.A_BASE, sa, "A at the end")
        return {"converged": secs is not None, "secs": secs, "needed": needed_action,
                "before": before, "after": after}
    finally:
        if CUT == "pause" and subprocess.run(["podman", "inspect", "-f", "{{.State.Status}}", CTR_B],
                                             capture_output=True, text=True).stdout.strip() == "paused":
            podman("unpause", CTR_B)
        close(c.A_BASE, sa); close(c.B_BASE, sb)


# ── feed ───────────────────────────────────────────────────────────────────────

def entries(base, sid):
    try:
        return int(feed.feed_state(base, sid).get("entries") or 0)
    except (TypeError, ValueError):
        return 0


def run_feed(node_peer):
    sa = meet.new_session(meet.A_BASE); sb = meet.new_session(meet.B_BASE)
    A, B = meet.A_BASE, meet.B_BASE
    try:
        if not (meet.wait_boot(A, sa, "A") and meet.wait_boot(B, sb, "B")):
            return None
        if not (meet.provision(A, sa, node_peer, "A") and meet.provision(B, sb, node_peer, "B")):
            print("precondition: connector"); return None
        meet.goto(A, sa); meet.goto(B, sb)
        if not (meet.wait_boot(A, sa, "A") and meet.wait_boot(B, sb, "B")):
            return None
        meet.open_shell(A, sa, "A"); meet.open_shell(B, sb, "B")
        pa, pb = meet.bound_peer_id(A, sa, "A"), meet.bound_peer_id(B, sb, "B")
        print(f"peer A = {pa}\npeer B = {pb}")
        for base, sid, lbl in ((A, sa, "A"), (B, sb, "B")):
            if not meet.until_listed(base, sid, "connector ls", "●", tries=3):
                meet.provision(base, sid, node_peer, lbl)
        for base, sid in ((A, sa), (B, sb)):
            meet.run_until(base, sid, f"meet tag {meet.TAG}",
                           meet.shell_says(base, sid, "meeting at"), tries=10)
        if until(lambda: pb in meet.met_ids(A, sa) and pa in meet.met_ids(B, sb), 45) is None:
            print("precondition: the meet did not introduce the two peers"); return None

        # A posts once; B follows and reads it live.
        if not (feed.open_feed(A, sa, "A") and feed.open_tab(A, sa, "yours")):
            return None
        feed.post_once(A, sa, "before from A")
        if not (feed.open_feed(B, sb, "B") and feed.open_tab(B, sb, "sources")):
            return None
        feed.follow(B, sb, pa)
        if until(lambda: feed.feed_state(B, sb).get("follows", 0) > 0, 20) is None:
            print("precondition: the follow did not take"); return None
        feed.open_tab(B, sb, "read")
        st = feed.feed_state(B, sb)
        if pa in (st.get("known_ids") or []):
            feed.select_publisher(B, sb, pa)
        if until(lambda: entries(B, sb) >= 1, 60) is None:
            print(f"precondition: B never read A's first post — {feed.feed_state(B, sb)}"); return None
        print(f"  B reads A's feed: entries={entries(B, sb)} via={feed.feed_state(B, sb).get('via')!r}")
        before = h4(B, sb, "B before the cut")
        n0 = entries(B, sb)

        needed_action = None
        mark_departure(f"census {CUT}")
        ALIVE[:] = [(A, sa)] if CUT != "author-away" else [(B, sb)]
        if CUT == "pause":
            if not podman("pause", CTR_B): return None
            print(f"\nB paused; A posts while B is gone; away {AWAY_S}s")
            time.sleep(5)
            print("  A posts:", feed.post_once(A, sa, MISSED))
            idle(max(0, AWAY_S - 5))
            if not podman("unpause", CTR_B): return None
            print("B unpaused — its Feed window never closed; nobody writes from here on")
        elif CUT == "away":
            meet.rq(B, "POST", f"/session/{sb}/url", {"url": "about:blank"})
            print(f"\nB left the app; A posts while B is gone; away {AWAY_S}s")
            time.sleep(5)
            print("  A posts:", feed.post_once(A, sa, MISSED))
            idle(max(0, AWAY_S - 5))
            meet.goto(B, sb)
            if not meet.wait_boot(B, sb, "B (back)"): return None
            time.sleep(3)
            if feed.feed_state(B, sb).get("error") == "no-feed-window":
                needed_action = "no Feed window restored; B reopened it"
                print(f"  {needed_action}")
                feed.open_feed(B, sb, "B"); feed.open_tab(B, sb, "read")
                st = feed.feed_state(B, sb)
                if pa in (st.get("known_ids") or []):
                    feed.select_publisher(B, sb, pa)
        else:  # author-away
            meet.rq(A, "POST", f"/session/{sa}/url", {"url": "about:blank"})
            print(f"\nA left the app; away {AWAY_S}s; B sits with A's feed open")
            idle(AWAY_S)
            meet.goto(A, sa)
            if not meet.wait_boot(A, sa, "A (back)"): return None
            if not (feed.open_feed(A, sa, "A") and feed.open_tab(A, sa, "yours")):
                return None
            print("  A (back) posts:", feed.post_once(A, sa, MISSED))

        ALIVE[:] = [(A, sa)]
        target = n0 + 1 if CUT != "away" else 2
        secs = until(lambda: entries(B, sb) >= target, CONVERGE_BUDGET_S)
        fin = feed.feed_state(B, sb)
        print(f"  B shows the missed post: {secs is not None}  after {secs}s  "
              f"(entries={fin.get('entries')} via={fin.get('via')!r})")
        if secs is None:
            print(f"  B's feed text: {fin.get('text', '')[:300]!r}")
        after = h4(B, sb, "B after the return")
        h4(A, sa, "A at the end")
        return {"converged": secs is not None, "secs": secs, "needed": needed_action,
                "before": before, "after": after}
    finally:
        if CUT == "pause" and subprocess.run(["podman", "inspect", "-f", "{{.State.Status}}", CTR_B],
                                             capture_output=True, text=True).stdout.strip() == "paused":
            podman("unpause", CTR_B)
        close(A, sa); close(B, sb)


def main():
    node_peer = sys.argv[1]
    print(f"SURFACE={SURFACE} CUT={CUT} AWAY_S={AWAY_S} CONVERGE_BUDGET_S={CONVERGE_BUDGET_S} "
          f"MODE={c.MODE}")
    if CUT == "pause" and not CTR_B:
        print("CTR_B unset — run under rung1_repro.sh"); return 1
    r = run_chat(node_peer) if SURFACE == "chat" else run_feed(node_peer)
    if r is None:
        print(f"\nCENSUS surface={SURFACE} cut={CUT} result=PRECONDITION-FAILED")
        return 1
    print(f"\nCENSUS surface={SURFACE} cut={CUT} converged={r['converged']} secs={r['secs']} "
          f"needed_action={r['needed']!r} h4_after={json.dumps(r['after'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
