#!/usr/bin/env python3
"""**Our browser reads a feed out of a LIVE `entity-workbench-go` peer's tree,
over a WebSocket it dialled itself.** Two implementations, one connection, no
origin, no CDN, nothing on disk between them.

## What this is the first of, stated precisely so it is not overclaimed

Every cross-implementation result this repo holds is **bytes somebody published**:
`crossimpl_feed` walks a vendored Go emission off disk, `crossimpl_go` consumes
core-go's publisher over HTTP, `crossimpl_go_live` fetches a live core-go origin.
All three are *a publisher writes, a consumer reads a published tree.* None of
them opens a connection to the other implementation's **peer**.

And on the live side the mirror image held: `spike_feed_over_webrtc.py` reads a
feed across a real §6.5 data channel and says so in its own caveats — *"Nothing
cross-implementation. Both sides are this app."*

This gate is the intersection those two leave empty:

| gate | impls | live connection | what carries the feed |
|---|---|---|---|
| `crossimpl_feed` | two | no | a directory of their bytes |
| `crossimpl_go_live` | two | no (HTTP fetch) | their signed root at an origin |
| `spike_feed_over_webrtc` | **one** | yes | a §6.5 data channel |
| **this** | **two** | **yes** | **a WebSocket to their peer** |

So the claim is: *the feed vocabulary crosses a live connection between two
independently-written implementations, and the reader is not the writer.*

## The three assertions that make it non-vacuous

1. **`data-via == "feed.via.live"`.** The panel publishes which leg served it as a
   stable attribute. A gate that only checked *"the posts are on screen"* would
   pass on a published-origin fallback or a mirror — and the Go author here
   publishes **no signed root at all** (`post` writes the tree; `publish` is a
   separate verb we deliberately never run), so a non-live `via` would mean the
   reader found bytes somewhere it should not have been looking.
2. **`attributed == entries`.** `FEED-R2`'s per-entry detached signature,
   verified by our code over a signature **their** code produced. This is the
   cross-impl content of the run: the transport is not supposed to touch
   attribution, and neither is the implementation boundary.
3. **The handshake authenticated the id their own `info` prints.** The shell's
   `← connected to <short>` is matched against `short_pid(XI_GO_PID)` — computed
   here from the full id the rig read out of their peer — so a run that connected
   to *something* cannot pass. `panel_peer` is then checked against the same id:
   entries arriving is worthless if they are somebody else's.

## ⭐ `B-14`, and the one thing this closes that the published leg could not

`entity-workbench-go` asked us to report **which path answered**, not the answer,
after their own reader returned all 34 entries correctly attributed with every
index lookup missed — §4.3 rule 6's enumeration fallback hiding a broken primary.
*No assertion phrased over the answer can fail.*

Our published leg answers that structurally: `PublishedTree` does not override
`FeedSource::list`, so an index miss there is a loud `NoIndex` and can never be a
quiet success. **The live leg has no such protection** — `feed_peer` DOES
implement `list` — so this is precisely the arm that can carry their defect, and
it was silent until `feed_read`'s two `feed-read:` lines landed with this gate.
This spike asserts the line, so the path is a measured fact per run and not an
inference from the count.

## ⚠ What a green run does NOT prove

  * **Nothing about authorization.** Their side runs `-open-access` (their dev
    flag for wildcard grants) and ours runs `debug_open_grants: true` inside
    `PeerManager`. Both postures are wide open by different routes, so this
    measures reachability and encoding, never permission. The day either side
    enforces, the thing to gate is that a refusal does NOT render as *"this
    publisher has posted nothing"*.
  * **Nothing about discovery.** The browser is handed one address to dial. mDNS
    is out of scope here, and their listener in fact reports it could not
    announce (`mdns: peer not listening`) — recorded in the rig's log, not
    asserted on.
  * **Nothing about their published leg.** The author publishes no signed root;
    that corridor is `crossimpl_feed`'s and is already cut both ways.

Driven by `rig.sh`; `XI_GO_PID` / `XI_GO_WS` / `XI_GO_POSTS` come from
`go_author.sh` through it.
"""

import json
import os
import sys
import time

# The browser helpers are the WebRTC rig's, reused rather than re-grown: session
# lifecycle, boot waiting, the retry-until-confirmed Shell driver and the Feed
# window probe are all solved there, and every one of those solutions is a bug
# this file would otherwise rediscover. They read their bases from the
# environment, which is why this import comes after the env is set.
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "webrtc-rung1"))
os.environ.setdefault("RTC_A_BASE", os.environ.get("XI_GRID", "http://localhost:4458"))
os.environ.setdefault("RTC_APP", os.environ.get("XI_APP", "http://host.containers.internal:8095"))

import spike_meet_then_chat as meet          # noqa: E402
import spike_feed_over_webrtc as feedspike   # noqa: E402

GO_WS = os.environ.get("XI_GO_WS", "ws://host.containers.internal:9311/ws")
GO_PID = os.environ.get("XI_GO_PID", "")
POSTS = int(os.environ.get("XI_GO_POSTS", "3"))
WB_REF = os.environ.get("XI_WB_REF", "unknown")

# --- XI_FALSIFY — the gate pointed at itself ---------------------------------
# A gate nobody has made fail is a gate nobody has tested. Two neuters, each
# removing exactly one precondition of the claim, run by `rig.sh`:
#
#   no-listener  the author's container is removed before the browser dials.
#                Everything else is identical. A gate that still passed would be
#                reading those entries from somewhere other than the connection
#                — which is the one way a cross-impl claim can be hollow.
#   wrong-peer   the browser connects to the author as usual and then follows a
#                DIFFERENT real Go identity from the same store that nothing
#                listens on. This separates *"a connection exists"* from *"these
#                entries came from the peer at the other end of it"* — a reader
#                that answered from a cache, or that bound the wrong subject,
#                passes the first and fails this.
#
# Both must FAIL (exit 1). `rig.sh` inverts the exit code and says so, so a
# neuter that quietly passes is itself a red.
FALSIFY = os.environ.get("XI_FALSIFY", "").strip()
DECOY_PID = os.environ.get("XI_DECOY_PID", "")

BASE = meet.A_BASE


def short_pid(pid):
    """`entity-shell`'s own abbreviation — `display::short_pid`, ported.

    Ported rather than pattern-matched: the gate's identity check is *"the peer
    we handshook with is the one THEIR tree names"*, and a substring search for
    a prefix would also match a different peer sharing eight characters. If the
    upstream format changes this assertion reds, which is the correct outcome —
    a silent pass would be an identity check that had stopped checking.
    """
    return pid[:8] + "..." + pid[-6:] if len(pid) > 16 else pid


def main():
    if not GO_PID:
        print("!! XI_GO_PID is empty — the rig did not read the Go author's id. "
              "Without it this gate cannot tell their peer from any other, so it "
              "refuses rather than asserting something weaker.")
        return 1

    # **Both implementations named by commit, in the gate's own output.** A
    # cross-impl result whose two halves cannot be re-derived is an anecdote; and
    # ours is the pair `(this repo, entity-core-rust)` because the kernel is a
    # path dependency with no cross-repo lockfile.
    print(f"reader : this app @ {os.environ.get('XI_PAIR', 'unknown')}, "
          f"dist served at {meet.APP}")
    print(f"author : entity-workbench-go @ {WB_REF} over entity-core-go @ "
          f"{os.environ.get('XI_CORE_GO_REF_USED', 'unknown')}"
          f"{'' if os.environ.get('XI_PINNED') == 'yes' else '  (UNPINNED — a sibling checkout, not a commit)'}")
    print(f"         {GO_PID}")
    print(f"dial   : {GO_WS}   expecting {POSTS} entries")
    print("NOTE: the Go author has run `post` and NOT `publish` — it holds no "
          "signed root, so no published or mirror leg can answer. The only path "
          "to those entries is the connection.\n")

    sid = meet.new_session(BASE)
    checks = {}
    final = {}
    try:
        if not meet.wait_boot(BASE, sid, "R"):
            print("\nRESULT: FAIL ❌ the reader never booted")
            return 1
        meet.open_shell(BASE, sid, "R")
        own = meet.bound_peer_id(BASE, sid, "R")
        print(f"  reader's own peer: {own}")
        # Not a formality: if the rig ever handed us our own id the whole gate
        # would read a local tree and pass.
        checks["the author is NOT this browser's own peer"] = bool(own) and own != GO_PID

        # ── 1. dial their peer ───────────────────────────────────────────────
        print(f"\n── 1. `connect {GO_WS}` ──")
        want = short_pid(GO_PID)
        ok, _ = meet.run_until(BASE, sid, f"connect {GO_WS}",
                               meet.shell_says(BASE, sid, "connected to"),
                               tries=12, gap=2.0)
        sb = meet.ex(BASE, sid, meet.SHELL_TEXT) or ""
        print(f"  shell reported a connection: {ok}")
        print(f"  expecting `← connected to {want}`")
        # ⭐ The identity half. `connect` prints the remote id the HANDSHAKE
        # settled on — not the string we typed — so this is the assertion that
        # the peer on the far end is the one their own `info` names.
        checks["⭐ the handshake authenticated THEIR peer id"] = want in sb
        if not (ok and want in sb):
            print("\n  the Shell said:")
            print("\n".join(f"    {l}" for l in sb.splitlines()[-12:]))
            print("\nRESULT: FAIL ❌ no live connection to the Go author")
            report(checks, sid, final)
            return 1

        # ── 2. follow them ──────────────────────────────────────────────────
        #
        # By typing the id, which is what a person does: their `info` is where a
        # Go operator reads it off, and there is no name service between the two
        # seats yet. The published-leg gates can discover a publisher from a
        # deployment document; a live peer you have just dialled is identified by
        # its id and by nothing else.
        print(f"\n── 2. follow {meet.short_pid(GO_PID)} ──")
        if not feedspike.open_feed(BASE, sid, "R"):
            print("\nRESULT: FAIL ❌ no Feed window")
            report(checks, sid, final)
            return 1
        if not feedspike.open_tab(BASE, sid, "sources"):
            print("\nRESULT: FAIL ❌ could not open Manage sources")
            report(checks, sid, final)
            return 1
        # `XI_FALSIFY=wrong-peer` follows the decoy instead — a real Go identity
        # nothing listens on. The connection above is unchanged, so what this
        # removes is not reachability but the binding between the subject and the
        # peer we are connected to.
        subject = DECOY_PID if FALSIFY == "wrong-peer" else GO_PID
        if FALSIFY == "wrong-peer":
            if not DECOY_PID:
                print("!! XI_FALSIFY=wrong-peer needs XI_DECOY_PID from the rig")
                return 1
            print(f"  NEUTERED: following the decoy {meet.short_pid(DECOY_PID)} "
                  "instead — nothing listens on it")
        print(f"  pressed Follow: {feedspike.follow(BASE, sid, subject)}")
        st = {}
        for _ in range(40):
            st = feedspike.feed_state(BASE, sid)
            if st.get("follows", 0) > 0:
                break
            time.sleep(0.5)
        print(f"  follows: {st.get('follows')}")
        checks["a Go peer can be followed by id"] = st.get("follows", 0) > 0

        # ── 3. read it ──────────────────────────────────────────────────────
        print("\n── 3. open their feed ──")
        if not feedspike.open_tab(BASE, sid, "read"):
            print("\nRESULT: FAIL ❌ could not open the reading pane")
            report(checks, sid, final)
            return 1
        st = feedspike.feed_state(BASE, sid)
        if subject in (st.get("known_ids") or []):
            print(f"  selecting them off the browse list: "
                  f"{feedspike.select_publisher(BASE, sid, subject)}")
        else:
            print(f"  the pane is already on a publisher "
                  f"(nobody={st.get('nobody')!r}) — nothing to select")

        for _ in range(80):
            final = feedspike.feed_state(BASE, sid)
            if final.get("via") or (final.get("entries") or "0") != "0":
                break
            time.sleep(0.5)

        n = int(final.get("entries") or 0)
        via = final.get("via")
        attributed = final.get("attributed") or 0
        panel = final.get("panel_peer") or ""
        print(f"\n  entries={n}  via={via!r}  attributed={attributed}")
        print(f"  panel is showing: {panel[:60]!r}")

        # ⭐⭐ THE DISCRIMINATING ROW.
        checks["⭐ the LIVE leg served it (data-via)"] = via == "feed.via.live"
        checks["⭐ their entries crossed the connection"] = n >= POSTS
        checks["the panel is showing THEIR peer"] = GO_PID in panel
        # The cross-impl content: our verifier over their signatures.
        checks["⭐ every entry kept THEIR signature (FEED-R2)"] = n > 0 and attributed >= n
        # Their text, not just their count — an entry whose body did not survive
        # the hop would still be counted and still be attributed.
        body = final.get("text") or ""
        checks["their post bodies arrived intact"] = all(
            f"post {i} from a Go peer" in body for i in range(1, POSTS + 1)
        )

        # ⭐ B-14: which §4.3 path answered. Read off the log line, not inferred
        # from the count — a one-page feed gives the same answer either way.
        lines = [l for l in meet.log_lines(BASE, sid) if "feed-read:" in l]
        by_index = any("INDEX" in l and GO_PID in l for l in lines)
        by_enum = any("ENUMERATION" in l and GO_PID in l for l in lines)
        print(f"  §4.3 path: index={by_index}  enumeration={by_enum}")
        for l in lines:
            if GO_PID in l:
                print(f"    {l[:240]}")
        # Either path is a conformant answer, so this asserts that ONE of them
        # reported — i.e. that the reader said which, which is the whole of
        # `B-14`. Which one it was is printed, and the rig records it.
        checks["⭐ B-14: the reader reported WHICH path answered"] = by_index != by_enum

        if via is not None and via != "feed.via.live":
            print(f"\n  ⛔ served by {via!r}, NOT the live leg. The Go author "
                  "publishes no signed root, so this is not a fallback working — "
                  "it is the reader reading something it should not have found.")

        report(checks, sid, final)
        ok_all = all(checks.values())
        print(f"\nRESULT: {'PASS ✅ a Go peer’s feed was read over a live connection' if ok_all else 'FAIL ❌'}")
        return 0 if ok_all else 1
    finally:
        meet.rq(BASE, "DELETE", f"/session/{sid}")


def report(checks, sid, final):
    print("\n── cross-impl live feed gate ──")
    for k, v in checks.items():
        print(f"   {'✅' if v else '❌'}  {k}")
    if all(checks.values()):
        return
    # Diagnostics only on a failure, and the feed-route line first: it is the
    # D13 channel and it reports every resolution including the ordinary one, so
    # its ABSENCE is itself the finding — it means the walk never resolved.
    print("\n── feed-route lines ──")
    said = [l for l in meet.log_lines(BASE, sid) if "feed-route:" in l]
    print("\n".join(f"  {l[:300]}" for l in said) if said
          else "  (none — the route never resolved)")
    print("\n── the Shell ──")
    print(meet.ex(BASE, sid, meet.SHELL_TEXT))
    print("\n── the panel ──")
    print(f"  {(final or {}).get('text')}")


if __name__ == "__main__":
    sys.exit(main())
