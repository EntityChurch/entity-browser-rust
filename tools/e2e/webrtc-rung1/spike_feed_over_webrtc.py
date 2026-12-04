#!/usr/bin/env python3
"""Two browsers meet at a name, then one READS THE OTHER'S FEED over the live
§6.5 data channel — no origin, no CDN, no HTTP pull of anybody's tree.

WHY THIS GATE EXISTS, AND WHAT WAS MISSING WITHOUT IT.

`feed_route` plans a ladder of three legs — live, published, mirror — and two of
the three had a browser gate:

    published  →  a_published_feed_reaches_a_browser_over_its_authors_own_origin
    mirror     →  a_gathered_feed_reaches_a_browser_that_cannot_reach_its_author
    live       →  (nothing)

`feed_peer::PeerFeedSource` is wired into the shipped Feed window — the model
builds the route with `connected` from `peer_liveness` and hands the poller a
`DispatchHandle` — and **no test had ever read a feed across a real connection.**
Every live-leg assertion in the tree is native, against a `FeedSource` double
that resolves a key out of a map. That is the arm the operator's question is
about: *"if I WebSocket to another peer or whatever it may be, everything should
work … the transport isn't specific to the feature."* This is the gate that can
say so, or fail.

`feed_peer`'s own module doc measured that claim before the module was written
and found it three-quarters true: the key space is identical (a publish is a
projection of the tree, so the key a signed-root consumer resolves and the path
a live reader dispatches at are the same string with a peer segment in front),
`FeedSource` was already abstracted at the right level, and the authority models
differ legitimately (root-anchored vs connection-anchored). What it could NOT
check from inside a native test is whether the whole stack agrees across a real
channel. Hence this.

⭐ THE ONE ASSERTION THAT MAKES THIS NON-VACUOUS: `data-via`.

A gate that only checked *"B can see A's posts"* would pass on an HTTP fallback
and would pass on a mirror. The panel publishes which leg served it as a stable,
non-localized attribute (`[data-field="feed-via"]`'s `data-via`), written by
`render_entries` from `Via::key()` — a `match`, so a fourth leg is a compile
error rather than a key that resolves to nothing. **`via == "feed.via.live"` is
the claim.** Entries arriving by any other leg is a FAIL here, not a pass, and
the spike prints the leg it actually got.

The second assertion worth having is `attributed == entries`: `FEED-R2`'s
per-entry detached signature is verified by the same code over the live channel
as over HTTP, so a live read that delivered bytes and lost attribution would be
a silent downgrade of exactly the property the transport is not supposed to
touch.

⚠ WHAT THIS GATE DOES NOT PROVE, STATED RATHER THAN DISCOVERED.

  * **Nothing about authorization.** `PeerManager::with_keypair_and_optional_connector`
    builds every peer with `debug_open_grants: true`, so a connected peer can
    read any path in the other's tree today and this read needs no grant. When
    enforcement flips, `ShareTarget::Prefix("/{author}/app/feed/")` is the grant
    this read wants — and the thing to gate then is that a 403 does NOT render
    as "this publisher has posted nothing". Unreachable today; see
    `feed_peer`'s module doc and `remote_read`'s table.
  * **Nothing cross-implementation.** Both sides are this app. A live read
    against `entity-workbench-go`'s peer is a different population and is their
    `B-13`; what this establishes is the half that has to work first, on our own
    form, before any cross-impl claim about live feed exchange means anything.
  * **No index.** A live read has no `app/feed/index` — the index is a publish
    artifact (`plan_index` builds it into the out-dir) — so this exercises
    §4.3 rule 6's enumeration fallback through `PeerFeedSource::list`, which is
    the live arm's override. That is the path, not an accident of the fixture.

Usage mirrors the other rung1 spikes; `rung1_repro.sh` drives it:

    SPIKE=spike_feed_over_webrtc.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh
"""

import os, sys, time

import spike_meet_then_chat as meet

A_BASE, B_BASE = meet.A_BASE, meet.B_BASE
ex, type_once = meet.ex, meet.type_once
SHELL_TEXT = meet.SHELL_TEXT

# How many posts A writes. **More than one, deliberately.** A single entry is
# served by a walk that stops after the first, so the enumeration fallback's
# collect-sort-truncate (`read_by_enumeration` ends with a sort and a reverse)
# would be exercised by a one-element list — which is to say not at all.
POSTS = int(os.environ.get("FEED_POSTS", "3"))

# The body A writes. Indexed, so an assertion can name WHICH post it wanted and
# a partial read is distinguishable from an empty one.
def post_text(i):
    return f"post {i} from A, read live"


# ---------------------------------------------------------------------------
# The probe — `tests/e2e_worker.rs`'s READ_FEED, narrowed to what this asks
# ---------------------------------------------------------------------------
#
# ⚠ **Kept in sync with the Rust probe BY HAND, and the fields are chosen so a
# drift shows up as a `None` rather than as a pass.** Every one of them is read
# off a `data-*` attribute rather than off rendered copy, which is the lesson
# that probe's own comments carry three times: an assertion keyed to a sentence
# reds when somebody rewords it in thirty locales, and worse, passes when the
# sentence happens to contain the word by accident.
READ_FEED = r"""
    const layer = document.getElementById('dom-layer');
    if (!layer) return JSON.stringify({error: 'no-dom-layer'});
    const root = layer.shadowRoot || layer;
    let win = null;
    for (const sec of root.querySelectorAll('section.window')) {
        const h = sec.querySelector('header h3');
        if (h && h.textContent.trim() === 'Feed') win = sec;
    }
    if (!win) return JSON.stringify({error: 'no-feed-window'});
    const entriesEl = win.querySelector('[data-field="feed-entries"]');
    const viaEl     = win.querySelector('[data-field="feed-via"]');
    const nobodyEl  = win.querySelector('[data-field="feed-nobody"]');
    return JSON.stringify({
        // The anti-vacuity anchor, unconditional and drawn by nothing else.
        body: !!win.querySelector('[data-field="feed-body-root"]'),
        // How many entries the READING pane claims, from its own count.
        //
        // ⚠ **Every field here is scoped to the OPEN pane, and that bit once.**
        // `follows` is on *Manage sources*, `own_posts` is on *Your feed*,
        // `entries` is on *Read* — a gate that wants two of them wants two
        // clicks, the same as a person. The first run of this spike asserted A's
        // own three posts through `entries` and got `null` while the panel text
        // plainly listed all three: the right answer read off the wrong pane's
        // container. The Rust probe's own comment says this; it is repeated here
        // because the cost of rediscovering it was a FAIL that looked like a
        // product defect.
        entries: entriesEl ? entriesEl.getAttribute('data-count') : null,
        // A's OWN posts, on *Your feed*. Counted per row rather than from a
        // count attribute, so a list that renders rows without updating a
        // counter cannot read as empty.
        own_posts: win.querySelectorAll('[data-field="feed-own-post-text"]').length,
        // ⭐ WHICH LEG SERVED. The whole point of this spike.
        via: viaEl ? viaEl.getAttribute('data-via') : null,
        // How many carry FEED-R4's attributed verdict. `data-attributed`, which
        // is what `render_entries` writes — checked against `dom/feed.rs:1323`
        // rather than guessed, because a selector that matches nothing reports
        // 0 and 0 is a number an assertion can be written around.
        attributed: win.querySelectorAll('[data-attributed="true"]').length,
        // Which nobody-selected state we are in, or null when somebody is.
        nobody: nobodyEl ? nobodyEl.getAttribute('data-reason') : null,
        // The browse list, by peer id — who this profile can reach.
        //
        // ⚠ **Present only while NOBODY is selected.** The reading pane shows
        // either the browse list or one publisher's feed, never both, so this is
        // empty exactly when `panel_peer` is set. Asserting on it after a
        // selection is asserting that a pane did not do its job.
        known_ids: Array.from(
            win.querySelectorAll('[data-field="feed-known-open"]')
        ).map(b => (b.getAttribute('data-peer') || '').trim()),
        // ⭐ WHOSE feed the panel is showing, in full. The anti-mis-binding
        // check: entries arriving is worthless if they are somebody else's, and
        // this is the same discipline the chat spike applies when it asserts a
        // conversation bound the id its own meet handed it.
        panel_peer: (() => {
            const el = win.querySelector('[data-field="feed-panel-peer"]');
            return el ? (el.textContent || '').replace(/\s+/g, '') : null;
        })(),
        follows: win.querySelectorAll('[data-field="feed-follows"] > div').length,
        // Last, and only for a failure report: never asserted on.
        text: (win.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 600),
    });
"""


def feed_state(base, sid):
    """The Feed window's state as a dict, or `{'error': ...}`."""
    import json
    raw = ex(base, sid, READ_FEED)
    try:
        return json.loads(raw) if isinstance(raw, str) else {"error": f"non-string:{raw!r}"}
    except Exception as e:  # a probe that cannot parse is a failure, not a retry
        return {"error": f"unparseable:{e}"}


def open_feed(base, sid, label):
    """Spawn the Feed window and wait for its BODY, not for the click."""
    ex(base, sid, meet.spawn_script("Feed"))
    for _ in range(50):
        st = feed_state(base, sid)
        if st.get("body"):
            print(f"  {label}: Feed window body rendered ✓")
            return True
        time.sleep(0.2)
    print(f"  {label}: Feed window never rendered its body — {feed_state(base, sid)}")
    return False


def open_tab(base, sid, tab):
    """Click a pane and wait for the witness.

    **Waits on the pane, not on the click.** A press queues an
    `Action::WindowEvent`; the pane exists only after the frame that handles it,
    and returning on `'clicked'` is what made three Rust helpers race the
    repaint and then blame the pane for the window not being there yet.
    """
    script = (
        "const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;"
        "let w=null;for(const s of r.querySelectorAll('section.window')){"
        "const h=s.querySelector('header h3');"
        "if(h&&h.textContent.trim()==='Feed')w=s;}"
        "if(!w)return 'no-feed-window';"
        f"const b=w.querySelector('[data-field=\"feed-tab\"][data-tab=\"{tab}\"]');"
        "if(!b)return 'no-such-tab';"
        "if(b.getAttribute('aria-selected')==='true')return 'already-open';"
        "b.click();return 'clicked';"
    )
    for _ in range(30):
        out = ex(base, sid, script)
        if out in ("already-open", "clicked"):
            time.sleep(0.4)
            return True
        time.sleep(0.2)
    print(f"    could not open the {tab} pane: {out}")
    return False


def post_once(base, sid, text):
    """Type into the composer and press Post.

    **Dispatches a real `input` event.** The box is draft-tracked, so the value
    the button reads comes from `ctx.drafts` — setting `.value` alone measures
    an empty post while looking like it measured a real one.
    """
    script = (
        "const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;"
        "let w=null;for(const s of r.querySelectorAll('section.window')){"
        "const h=s.querySelector('header h3');"
        "if(h&&h.textContent.trim()==='Feed')w=s;}"
        "if(!w)return 'no-feed-window';"
        "const i=w.querySelector('[data-field=\"feed-post-text\"]');"
        "if(!i)return 'no-input';"
        f"i.value={text!r};"
        "i.dispatchEvent(new Event('input',{bubbles:true}));"
        "const b=w.querySelector('[data-field=\"feed-post\"]');"
        "if(!b)return 'no-post-btn';"
        "b.click();return 'clicked';"
    )
    return ex(base, sid, script)


def follow(base, sid, peer_id):
    """Type a peer id into the follow box and press Follow."""
    script = (
        "const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;"
        "let w=null;for(const s of r.querySelectorAll('section.window')){"
        "const h=s.querySelector('header h3');"
        "if(h&&h.textContent.trim()==='Feed')w=s;}"
        "if(!w)return 'no-feed-window';"
        "const i=w.querySelector('[data-field=\"feed-peer\"]');"
        "if(!i)return 'no-input';"
        f"i.value={peer_id!r};"
        "i.dispatchEvent(new Event('input',{bubbles:true}));"
        "const b=w.querySelector('[data-field=\"feed-follow\"]');"
        "if(!b)return 'no-follow-btn';"
        "b.click();return 'clicked';"
    )
    return ex(base, sid, script)


def select_publisher(base, sid, peer_id):
    """Open a publisher from the browse list, **by `data-peer`**.

    Never by position: the browse rows are per-peer, and a positional selector
    would pass a build that opened the wrong publisher — which is the defect a
    reader could not possibly notice.
    """
    script = (
        "const l=document.getElementById('dom-layer');const r=l.shadowRoot||l;"
        "let w=null;for(const s of r.querySelectorAll('section.window')){"
        "const h=s.querySelector('header h3');"
        "if(h&&h.textContent.trim()==='Feed')w=s;}"
        "if(!w)return 'no-feed-window';"
        f"const b=w.querySelector('[data-field=\"feed-known-open\"][data-peer=\"{peer_id}\"]');"
        "if(!b)return 'no-row-for-that-peer';"
        "b.click();return 'clicked';"
    )
    return ex(base, sid, script)


def main():
    node_peer = sys.argv[1]
    print(f"MODE={meet.MODE}   posts: {POSTS}")
    print(f"signaling node: {node_peer}   tag: {meet.TAG!r}")
    print("NOTE: the browsers are handed no addresses and no origins — the ONLY "
          "path between them is the §6.5 data channel, so the published leg "
          "cannot be what answers.\n")

    sa = meet.new_session(A_BASE)
    sb = meet.new_session(B_BASE)
    checks = {}
    try:
        if not (meet.wait_boot(A_BASE, sa, "A") and meet.wait_boot(B_BASE, sb, "B")):
            return 1

        # ── 1. the connector, then a reload ──────────────────────────────────
        print("\n── 1. add the connector, then reload ──────────")
        if not (meet.provision(A_BASE, sa, node_peer, "A")
                and meet.provision(B_BASE, sb, node_peer, "B")):
            print("\nRESULT: FAIL ❌ could not register the connector")
            return 1
        meet.goto(A_BASE, sa)
        meet.goto(B_BASE, sb)
        if not (meet.wait_boot(A_BASE, sa, "A") and meet.wait_boot(B_BASE, sb, "B")):
            return 1

        meet.open_shell(A_BASE, sa, "A")
        meet.open_shell(B_BASE, sb, "B")
        pa = meet.bound_peer_id(A_BASE, sa, "A")
        pb = meet.bound_peer_id(B_BASE, sb, "B")
        print(f"  peer A = {pa}\n  peer B = {pb}")
        if not (pa and pb and pa != pb):
            print("\nRESULT: FAIL ❌ distinct peer ids required")
            return 1
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            if not meet.until_listed(base, sid, "connector ls", "●", tries=3):
                meet.provision(base, sid, node_peer, lbl)

        # ── 2. both meet at the same name ───────────────────────────────────
        print(f"\n── 2. both `meet tag {meet.TAG}` ──────────────")
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            started, _ = meet.run_until(base, sid, f"meet tag {meet.TAG}",
                                        meet.shell_says(base, sid, "meeting at"), tries=10)
            print(f"  {lbl} meet started: {started}")
        learned_a, learned_b = [], []
        for i in range(45):
            time.sleep(1)
            learned_a, learned_b = meet.met_ids(A_BASE, sa), meet.met_ids(B_BASE, sb)
            if pb in learned_a and pa in learned_b:
                print(f"  both sides learned the other's id at t={i + 1}s")
                break
        checks["A met B's actual peer id"] = pb in learned_a
        checks["B met A's actual peer id"] = pa in learned_b
        if not (pb in learned_a and pa in learned_b):
            print("\nRESULT: FAIL ❌ the meet did not introduce the two peers")
            return 1

        # ── 3. A writes posts to its OWN tree ───────────────────────────────
        #
        # Local work only — a failure here is about the composer, not about
        # connectivity, and the two look identical from a "the feed was empty"
        # report. Separated for that reason.
        print(f"\n── 3. A posts {POSTS} entries to its own feed ─")
        if not open_feed(A_BASE, sa, "A"):
            print("\nRESULT: FAIL ❌ A has no Feed window")
            return 1
        if not open_tab(A_BASE, sa, "yours"):
            print("\nRESULT: FAIL ❌ A could not open the composer")
            return 1
        posted = 0
        for i in range(1, POSTS + 1):
            out = post_once(A_BASE, sa, post_text(i))
            if out != "clicked":
                print(f"    post {i}: {out}")
                break
            posted += 1
            time.sleep(1.2)  # the write is dispatched; let the frame land
        print(f"  A pressed Post {posted}/{POSTS} time(s)")
        # ⭐ **A's own pane must SHOW them, or the rest of this gate is measuring
        # an empty tree over a working channel** — which would fail for a reason
        # that has nothing to do with the transport and read as a live-leg bug.
        own = {}
        for _ in range(40):
            own = feed_state(A_BASE, sa)
            if own.get("own_posts", 0) >= POSTS:
                break
            time.sleep(0.5)
        print(f"  A's own feed shows: own_posts={own.get('own_posts')}")
        checks["a browser can WRITE its own feed"] = (
            posted == POSTS and own.get("own_posts", 0) >= POSTS
        )
        if not checks["a browser can WRITE its own feed"]:
            print(f"\nRESULT: FAIL ❌ A never wrote its feed — {own}")
            return 1

        # ── 4. B follows A, by the id its OWN meet handed it ────────────────
        #
        # `pa` here is the id B *learned* (asserted in phase 2), not a value
        # threaded in from the harness — the same discipline the chat spike
        # applies to binding a conversation.
        print(f"\n── 4. B follows A ({meet.short_pid(pa)}) ──────")
        if not open_feed(B_BASE, sb, "B"):
            print("\nRESULT: FAIL ❌ B has no Feed window")
            return 1
        if not open_tab(B_BASE, sb, "sources"):
            print("\nRESULT: FAIL ❌ B could not open Manage sources")
            return 1
        out = follow(B_BASE, sb, pa)
        print(f"  B pressed Follow: {out}")
        st = {}
        for _ in range(40):
            st = feed_state(B_BASE, sb)
            if st.get("follows", 0) > 0:
                break
            time.sleep(0.5)
        print(f"  B now follows {st.get('follows')} publisher(s)")
        checks["B can follow a peer it only MET"] = st.get("follows", 0) > 0
        if not checks["B can follow a peer it only MET"]:
            print(f"\nRESULT: FAIL ❌ the follow did not take — {st}")
            return 1

        # ── 5. B reads A's feed ─────────────────────────────────────────────
        print("\n── 5. B opens A's feed ────────────────────────")
        if not open_tab(B_BASE, sb, "read"):
            print("\nRESULT: FAIL ❌ B could not open the reading pane")
            return 1
        # ⭐ **Following lands the pane ON that publisher, so there is usually
        # nothing to select** — measured on the first green run: `entries=3`
        # arrived with `known_ids` empty and `nobody=None`, i.e. somebody was
        # already selected. The first cut of this spike asserted *"A appears in
        # the browse list"* here and reded on a pane that had done exactly what
        # it should, because the reading pane shows the list OR one publisher,
        # never both. Select only if we are actually on the list.
        st = feed_state(B_BASE, sb)
        if pa in (st.get("known_ids") or []):
            print(f"  A is on B's browse list; selecting: "
                  f"{select_publisher(B_BASE, sb, pa)}")
        else:
            print(f"  the pane is already on a publisher "
                  f"(nobody={st.get('nobody')!r}) — nothing to select")

        # ── 6. THE CLAIM: the entries arrived, and the LIVE leg served them ──
        print("\n── 6. which leg served, and what arrived ──────")
        final = {}
        for i in range(60):
            final = feed_state(B_BASE, sb)
            # Settle on either a leg reporting or entries landing, whichever
            # comes first; a panel still Loading has neither.
            if final.get("via") or (final.get("entries") or "0") != "0":
                break
            time.sleep(0.5)
        n = int(final.get("entries") or 0)
        via = final.get("via")
        attributed = final.get("attributed") or 0
        panel_peer = final.get("panel_peer")
        print(f"  entries={n}  via={via!r}  attributed={attributed}")
        print(f"  panel is showing: {panel_peer!r}  (nobody={final.get('nobody')!r})")

        # ⭐⭐ THE DISCRIMINATING ROW. Entries by any other leg is a FAIL.
        checks["⭐ the LIVE leg served the feed (data-via)"] = via == "feed.via.live"
        checks["B read A's posts across the connection"] = n >= POSTS
        # **Whose feed, not just how many.** Entries arriving is worthless if
        # they are somebody else's, and `pa` is the id B's own meet handed it.
        checks["the panel is showing A, the peer B met"] = (
            panel_peer is not None and pa in panel_peer
        )
        # `FEED-R2` is a property of the entry, not of how it arrived. A live
        # read that delivered bytes and lost attribution is a silent downgrade
        # of the one thing the transport must not touch.
        checks["every entry kept its author's signature"] = (
            n > 0 and attributed >= n
        )

        if via is not None and via != "feed.via.live":
            print(f"\n  ⛔ the feed was served by {via!r}, NOT the live leg. "
                  "This gate exists to tell those apart: a pass here would have "
                  "claimed the live arm works on the strength of a fallback.")

        print("\n── feed-over-webrtc gate ─────────────────────")
        for k, v in checks.items():
            print(f"   {'✅' if v else '❌'}  {k}")
        ok = all(checks.values())
        if not ok:
            for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
                print(f"\n[{lbl}] shell scrollback:\n{ex(base, sid, SHELL_TEXT)}")
            print(f"\n[B] feed panel text:\n  {final.get('text')}")
            # The feed-route decision, straight from the D13 channel. `describe`
            # emits one line per resolution including the ordinary one, so its
            # ABSENCE here is itself a finding: it means the walk never resolved.
            print("\n── feed-route lines (B) ──────────────────────")
            said = [l for l in meet.log_lines(B_BASE, sb) if "feed-route:" in l]
            print("\n".join(f"  {l[:300]}" for l in said) if said
                  else "  (none — the route never resolved)")
            print("\n── §6.5 establishment (failures per side) ────")
            for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
                fails = [l for l in meet.log_lines(base, sid)
                         if "negotiation to" in l and "failed" in l]
                print(f"  {lbl}: {len(fails)} failed"
                      + (f"\n     first: {fails[0][:300]}" if fails else ""))
        print(f"\nRESULT: {'PASS ✅ a feed was read over the live channel' if ok else 'FAIL ❌'}")
        return 0 if ok else 1
    finally:
        meet.rq(A_BASE, "DELETE", f"/session/{sa}")
        meet.rq(B_BASE, "DELETE", f"/session/{sb}")


if __name__ == "__main__":
    sys.exit(main())
