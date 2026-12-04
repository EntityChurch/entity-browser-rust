#!/usr/bin/env python3
"""THE OPERATOR'S SENTENCE, END TO END — in two real browsers, through the
windows and the app a person uses. No Shell verb anywhere (`B-130` item 5).

  "Connect to a peer, load an app, edit a file in the app, save it into this
   space, share it, it syncs, I edit it on the other computer and it syncs
   back — and if the app has it open, it reloads."

  0. Both browsers load the app the way the desktop's app server hands it out:
     `/?webrtc_node_peer=…&webrtc_node=…` (`app_server.rs` `redirect_target`).
  1. Peer Connections → Meet, by name. Each lists the other.
  2. A: Files → New folder.
  3. A: Apps → Wordsmith; types; File → Save as… → OUR picker → that folder → a name.
  4. A: Files → the folder lists the file; share it with B; let them keep it in sync.
  5. B: Files → Shared with me → the folder → Keep on this peer.
  6. B: Wordsmith → File → Open from My files… → B's kept folder → the file.
     B's editor holds A's words. B types more and saves.
  7. A — Wordsmith still open on the file, nobody touching A — reloads with
     B's words: the sync came back (two-way, `B-127`) and `x-fs-changed`
     reached the open app (`B-56`).

Needs a dist carrying the apps: `make e2e-webrtc-doc-app`.
"""
import os, sys, time

import spike_meet_then_chat as meet
import spike_shared_folder_over_webrtc as sf

A_BASE, B_BASE = meet.A_BASE, meet.B_BASE
ex, rq = meet.ex, meet.rq
APP_NAME = os.environ.get("DOC_APP", "wordsmith").strip().lower()
FOLDER = os.environ.get("DOC_FOLDER", "Letters").strip()
DOC = os.environ.get("DOC_NAME", "letter.txt").strip()
TAG = os.environ.get("MEET_TAG", "doc-round-trip").strip()
A_WORDS = "Hello from A."
B_WORDS = "And back from B."
ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"
SR = "const sr=document.getElementById('dom-layer').shadowRoot;"
poll = sf.poll


# ── the shell (outside any frame) ────────────────────────────────────────────
def provisioned_url(node_peer):
    worker = "worker=1&" if meet.MODE == "worker" else ""
    return f"{meet.APP}/?{worker}log=debug&webrtc_node_peer={node_peer}&webrtc_node={meet.NODE_WS}"


def open_window(base, sid, label):
    ex(base, sid, meet.spawn_script(label))
    return poll(lambda: ex(base, sid, meet._windows(label) + "return out.length>0;"), 30)


PC = meet._windows("Peer Connections") + "const w=out.length?out[out.length-1]:null;"


def meet_by_name(base, sid, label):
    """Peer Connections → Meet: mode `tag`, the name typed, Meet pressed."""
    if not open_window(base, sid, "Peer Connections"):
        print(f"  {label}: no Peer Connections window")
        return False
    ready = poll(lambda: ex(base, sid, PC + "return !!(w&&w.querySelector('[data-field=\"meet-start\"]'));"), 60)
    if not ready:
        note = ex(base, sid, PC + "return w?w.innerText.slice(0,400):'';")
        print(f"  {label}: no Meet button (no rendezvous node?) — window says: {note!r}")
        return False
    said = ex(base, sid, PC + (
        "const m=w.querySelector('[data-field=\"meet_mode\"]');const s=m&&(m.tagName==='SELECT'?m:m.querySelector('select'));"
        "if(s){s.value='tag';s.dispatchEvent(new Event('change'));}"
        "const i=w.querySelector('[data-field=\"meet_input\"]');const inp=i&&(i.tagName==='INPUT'?i:i.querySelector('input'));"
        "if(!inp)return 'no-input';inp.value=arguments[0];inp.dispatchEvent(new Event('input',{bubbles:true}));"
        "w.querySelector('[data-field=\"meet-start\"]').click();return 'pressed';"), [TAG])
    print(f"  {label}: Meet {TAG!r}: {said}")
    return said == "pressed"


def found_ids(base, sid):
    return meet.PID_RE.findall(ex(base, sid, meet.FOUND_TEXT) or "")


def picker_up(base, sid):
    return ex(base, sid, SR + "const p=sr.querySelector('[data-field=\"app-fs-picker\"]');return !!p&&!p.hasAttribute('hidden');")


def picker_click(base, sid, sel):
    return ex(base, sid, SR + "const e=sr.querySelector(arguments[0]);if(!e||e.hasAttribute('hidden'))return false;e.click();return true;", [sel])


def picker_row(base, sid, kind, text):
    return ex(base, sid, SR + (
        "const p=sr.querySelector('[data-field=\"app-fs-picker\"]');if(!p)return false;"
        "for(const r of p.querySelectorAll('[data-fs-row=\"'+arguments[0]+'\"]')){"
        "if((r.textContent||'').includes(arguments[1])){r.click();return true;}}return false;"), [kind, text])


def launch_app(base, sid, label):
    if not open_window(base, sid, "Apps"):
        ex(base, sid, SR + "const b=[...sr.querySelectorAll('.command-palette button')].find(x=>/apps/i.test(x.textContent||''));if(b)b.click();return !!b;")
    # Poll for THE card, not for any card: the built-in demo apps render
    # before the published catalog arrives, and a poll that stopped at the
    # first non-empty list reported "no wordsmith among 6" (2026-11-24).
    names = lambda: ex(base, sid, SR + "return [...sr.querySelectorAll('.app-card')].map(c=>(c.textContent||'').trim().split('\\n')[0]);") or []
    poll(lambda: any(APP_NAME in n.lower() for n in names()), 60)
    cards = names()
    idx = next((i for i, n in enumerate(cards) if APP_NAME in n.lower()), None)
    if idx is None:
        print(f"  {label}: no {APP_NAME!r} card among {len(cards)}: {cards[:10]}")
        return False
    ex(base, sid, SR + "[...sr.querySelectorAll('.app-card')][arguments[0]].click();return 1;", [idx])
    up = poll(lambda: ex(base, sid, SR + "return !!sr.querySelector('iframe.gm-frame');"), 60)
    ok = up and in_frame(base, sid, lambda: poll(lambda: ex(base, sid, "return !!document.querySelector('.ql-editor')&&!!document.querySelector('.docbar-menu-title');"), 60))
    print(f"  {label}: {APP_NAME} up: {bool(ok)}")
    return bool(ok)


# ── inside the app's frame ───────────────────────────────────────────────────
def in_frame(base, sid, fn):
    el = ex(base, sid, SR + "return sr.querySelector('iframe.gm-frame');")
    ref = list(el.values())[0] if isinstance(el, dict) else None
    if not ref:
        return None
    rq(base, "POST", f"/session/{sid}/frame", {"id": {ELEMENT_KEY: ref}})
    try:
        return fn()
    finally:
        rq(base, "POST", f"/session/{sid}/frame/parent", {})


def menu_item(base, sid, item):
    """File menu (the first title) → the item by its DocLink id, never its words."""
    def go():
        ex(base, sid, "document.querySelector('.docbar-menu-title').click();return 1;")
        return poll(lambda: ex(base, sid, "const b=document.querySelector('[data-item=\"'+arguments[0]+'\"]');if(!b)return false;b.click();return true;", [item]), 5, every=0.25)
    return in_frame(base, sid, go)


def editor_text(base, sid):
    return in_frame(base, sid, lambda: ex(base, sid, "const e=document.querySelector('.ql-editor');return e?e.innerText:'';")) or ""


def app_status(base, sid):
    return in_frame(base, sid, lambda: ex(base, sid, "const e=document.querySelector('.docbar-status');return e?e.textContent:'';")) or ""


def type_in_editor(base, sid, words):
    def go():
        el = rq(base, "POST", f"/session/{sid}/element", {"using": "css selector", "value": ".ql-editor"})["value"]
        ref = list(el.values())[0]
        rq(base, "POST", f"/session/{sid}/element/{ref}/click", {})
        ex(base, sid, "const e=document.querySelector('.ql-editor');const r=document.createRange();r.selectNodeContents(e);r.collapse(false);"
                      "const s=getSelection();s.removeAllRanges();s.addRange(r);return 1;")
        rq(base, "POST", f"/session/{sid}/element/{ref}/value", {"text": words})
        return True
    return in_frame(base, sid, go)


# ── the run ──────────────────────────────────────────────────────────────────
def main():
    node_peer = sys.argv[1]
    print(f"MODE={meet.MODE}  app={APP_NAME}  folder={FOLDER!r}  file={DOC}")
    sa = meet.new_session(A_BASE)
    sb = meet.new_session(B_BASE)
    checks = {}
    try:
        print("\n── 0. load the app as the desktop hands it out ─")
        for base, sid in ((A_BASE, sa), (B_BASE, sb)):
            rq(base, "POST", f"/session/{sid}/url", {"url": provisioned_url(node_peer)})
        if not (meet.wait_boot(A_BASE, sa, "A") and meet.wait_boot(B_BASE, sb, "B")):
            return 1

        print(f"\n── 1. Peer Connections → Meet {TAG!r} ──────────")
        pressed = meet_by_name(A_BASE, sa, "A") and meet_by_name(B_BASE, sb, "B")
        checks["both pressed Meet in Peer Connections (a node was provisioned)"] = bool(pressed)
        if not pressed:
            return report(checks, sa, sb)
        pa = pb = None

        def met():
            nonlocal pa, pb
            fa, fb = found_ids(A_BASE, sa), found_ids(B_BASE, sb)
            if fa and fb:
                pb, pa = fa[0], fb[0]
                return True
            return False
        ok = poll(met, 60)
        print(f"  A lists {pb}\n  B lists {pa}")
        checks["each lists the other in Peer Connections"] = bool(ok) and pa != pb
        if not checks["each lists the other in Peer Connections"]:
            return report(checks, sa, sb)

        print(f"\n── 2. A: Files → New folder {FOLDER!r} ─────────")
        sf.open_files(A_BASE, sa, "A")
        sf.click(A_BASE, sa, '[data-chip="my-files"]')
        poll(lambda: ex(A_BASE, sa, sf.NEW_FOLDER, [FOLDER]) == "clicked", 20)
        folder_id = poll(lambda: ex(A_BASE, sa, sf.FOLDER_PATH, [FOLDER]), 30)
        checks["A made the folder in Files"] = bool(folder_id)
        if not folder_id:
            return report(checks, sa, sb)

        print(f"\n── 3. A: {APP_NAME} → type → Save as… {DOC} ───")
        checks[f"A's {APP_NAME} opened"] = launch_app(A_BASE, sa, "A")
        if not checks[f"A's {APP_NAME} opened"]:
            return report(checks, sa, sb)
        type_in_editor(A_BASE, sa, A_WORDS)
        menu_item(A_BASE, sa, "doc-save-as")
        up = poll(lambda: picker_up(A_BASE, sa), 15)
        into = up and poll(lambda: picker_row(A_BASE, sa, "folder", FOLDER), 10)
        poll(lambda: ex(A_BASE, sa, SR + "const u=sr.querySelector('[data-field=\"app-fs-up\"]');return !!u&&!u.hasAttribute('hidden');"), 10)
        ex(A_BASE, sa, SR + "const n=sr.querySelector('[data-field=\"app-fs-name\"]');const i=n&&(n.tagName==='INPUT'?n:n.querySelector('input'));"
                            "if(!i)return 0;i.value=arguments[0];i.dispatchEvent(new Event('input',{bubbles:true}));return 1;", [DOC])
        saved = into and picker_click(A_BASE, sa, '[data-field="app-fs-save"]')
        closed = poll(lambda: not picker_up(A_BASE, sa), 15)
        st = poll(lambda: (lambda s: s if DOC in s else None)(app_status(A_BASE, sa)), 20)
        print(f"  picker={bool(up)} into-folder={bool(into)} saved={bool(saved)} closed={bool(closed)} status={st!r}")
        checks["A saved the document into the folder through OUR picker"] = bool(saved and closed and st)

        print("\n── 4. A: Files → share with B, keep in sync ───")
        sf.click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{folder_id}"]')
        listed = poll(lambda: sf.exists(A_BASE, sa, sf.row_sel(DOC)), 60)
        checks["the app's save is an ordinary file in A's folder"] = bool(listed)
        picked = poll(lambda: ex(A_BASE, sa, sf.PICK_TARGET, [pb]) == "picked", 30)
        time.sleep(2)
        sf.click(A_BASE, sa, '[data-field="files-share-folder"]')
        shared = poll(lambda: sf.exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"]'), 30)
        sf.click(A_BASE, sa, '[data-field="files-share-sync-toggle"]')
        on = poll(lambda: sf.exists(A_BASE, sa, '[data-field="files-share-sync"][data-syncable="on"]'), 30)
        print(f"  B offered={bool(picked)} shared={bool(shared)} sync-on={bool(on)}")
        checks["A shared it with B and let B keep it in sync"] = bool(picked and shared and on)
        if not all(checks.values()):
            return report(checks, sa, sb)

        print("\n── 5. B: Shared with me → Keep on this peer ───")
        sf.open_files(B_BASE, sb, "B")
        sf.click(B_BASE, sb, '[data-chip="shared-with-me"]')
        want = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{folder_id}"]'

        def keep_offered():
            if sf.exists(B_BASE, sb, '[data-field="files-shared-keep"]'):
                return True
            if sf.exists(B_BASE, sb, want):
                sf.click(B_BASE, sb, want)
                poll(lambda: sf.exists(B_BASE, sb, '[data-field="files-shared-file"]'), 15)
                if sf.exists(B_BASE, sb, '[data-field="files-shared-keep"]'):
                    return True
                sf.click(B_BASE, sb, '[data-field="files-shared-back"]')
            if not sf.exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
                sf.click(B_BASE, sb, '[data-field="files-shared-refresh"]')
            return False
        offered = poll(keep_offered, 150, every=3)
        if offered:
            sf.click(B_BASE, sb, '[data-field="files-shared-keep"]')
        said = offered and poll(lambda: (lambda n: n if n and "Keeping" not in n else None)(sf.notice(B_BASE, sb)), 120)
        print(f"  Keep offered={bool(offered)}  notice={said!r}")
        checks["B kept the folder (up to date)"] = bool(said) and "up to date" in said
        if not checks["B kept the folder (up to date)"]:
            # A measurement, never a pass: does B's NEXT sync land (a race on the
            # first one), or is B stuck? Read off the kept card, per member.
            sf.click(B_BASE, sb, '[data-chip="my-files"]')
            sf.click(B_BASE, sb, f'[data-field="files-folder"][data-folder-path="{folder_id}"]')
            later = poll(lambda: (lambda st: st if st == "current" else None)(
                ex(B_BASE, sb, SR + "const e=sr.querySelector('[data-field=\"files-kept\"]');return e?e.getAttribute('data-kept-state'):null;")), 60, every=3)
            line = ex(B_BASE, sb, SR + "const e=sr.querySelector('[data-field=\"files-kept-status\"]');return e?(e.textContent+' | '+(e.getAttribute('title')||'')):null;")
            print(f"  [measure] after the first sync failed: B's kept state within 60 s = {later!r}; line = {line!r}")
            return report(checks, sa, sb)
        sf.click(B_BASE, sb, '[data-chip="my-files"]')
        poll(lambda: ex(B_BASE, sb, sf.FOLDER_PATH, [FOLDER]), 30)

        print(f"\n── 6. B: {APP_NAME} → Open from My files → edit → Save ─")
        checks[f"B's {APP_NAME} opened"] = launch_app(B_BASE, sb, "B")
        if not checks[f"B's {APP_NAME} opened"]:
            return report(checks, sa, sb)
        menu_item(B_BASE, sb, "doc-open")
        up = poll(lambda: picker_up(B_BASE, sb), 15)
        into = up and poll(lambda: picker_row(B_BASE, sb, "folder", FOLDER), 10)
        chose = into and poll(lambda: picker_row(B_BASE, sb, "file", DOC), 15)
        if chose and picker_up(B_BASE, sb):
            picker_click(B_BASE, sb, '[data-field="app-fs-choose"]')
        got = poll(lambda: A_WORDS in editor_text(B_BASE, sb), 30)
        print(f"  picker={bool(up)} kept-folder={bool(into)} file={bool(chose)}  B's editor: {editor_text(B_BASE, sb)!r}")
        checks["B's app opened A's document from B's kept copy"] = bool(got)
        if not got:
            return report(checks, sa, sb)
        type_in_editor(B_BASE, sb, " " + B_WORDS)
        menu_item(B_BASE, sb, "doc-save")
        st = poll(lambda: (lambda s: s if s and "sav" in s.lower() and "not" not in s.lower() else None)(app_status(B_BASE, sb)), 20)
        print(f"  B's status after Save: {st!r}  (B's page clock at save: {ex(B_BASE, sb, 'return Date.now();')} ms)")
        checks["B saved the edit"] = bool(st)

        print("\n── 7. A: the open app reloads with B's words ──")
        t0 = time.time()
        back = poll(lambda: B_WORDS in editor_text(A_BASE, sa), 180, every=3)
        print(f"  after {time.time() - t0:.0f}s: A's editor: {editor_text(A_BASE, sa)!r}  status: {app_status(A_BASE, sa)!r}")
        checks["B's edit synced back to A with no press on A (two-way)"] = bool(back)
        # Structural, never the status words (DocLink overwrites "Reloaded …" with
        # "… saved in My files" a moment later): the host's notice counter on A's
        # frame moved, and A's OPEN editor holds B's words with nothing pressed on A.
        notices = ex(A_BASE, sa, SR + "const f=sr.querySelector('iframe.gm-frame');return f?(f.getAttribute('data-app-fs-notices')||'0'):'0';")
        print(f"  x-fs-changed notices posted to A's app: {notices}")
        # B-152: the doorbell's own account of this round — whether each side
        # held a subscription on the other's copy, and which syncs it rang for.
        # A latency near the 30 s timer with no `ringing` line on A is the
        # doorbell not being there, not the doorbell being slow.
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            lines = ex(base, sid, "return (window.__entity_browser_log||[]).map(e=>JSON.stringify(e))") or []
            said = [l for l in lines if "doorbell" in l or "folder-sync: pulled" in l
                    or ("deliver" in l.lower() and ("WARN" in l or "ERROR" in l or "fail" in l.lower()))]
            print(f"  {lbl}: {len(said)} doorbell/pull log line(s)")
            for l in said[-15:]:
                print(f"    {lbl} | {l[:320]}")
            # B-152 B→A: the PUBLISHER's engine says whether it matched A's
            # subscription, queued, sent, and how the send ended. A bell that is
            # held but never rings is one of these stopping; only the engine's
            # own lines say which (EXTENSION-SUBSCRIPTION engine debug points).
            stages = ("subscription: created", "subscription: unsubscribe", "subscription: subscribe request_id",
                      "subscription sync hook: processing event", "queuing notification for delivery",
                      "subscription engine: delivering notification", "subscription engine: delivery succeeded",
                      "subscription engine: delivery failed", "chain-error", "chain_error")
            eng = [l for l in lines if any(k in l for k in stages)]
            counts = {k: sum(k in l for l in eng) for k in stages}
            print(f"  {lbl}: subscription engine, by stage: {counts}")
            # WHOSE engine holds each subscription: the record's stored path is
            # `/{that local peer}/system/subscription/…`. A profile runs more than
            # one local peer over one tree; a subscription held by the peer the
            # connection landed on, for paths another local peer writes, is never
            # matched by the writer's engine.
            held = sorted({l.split("stored path = ")[1].split("/system/subscription/")[0]
                           for l in lines if "tree put: stored path = " in l and "/system/subscription/sub-" in l})
            writers = sorted({l.split("stored path = ")[1].split("/files/")[0]
                              for l in lines if "tree put: stored path = " in l and "/files/" in l})
            print(f"  {lbl}: subscription records stored under {held}; files/ written under {writers}")
            # Each `subscription: created` id is `sub-{ms}000000`: when the bell
            # on THIS side's copy came to exist, to compare with B's save above. A
            # bell created after the save had nothing to ring for.
            made = [l.split("subscription_id = sub-")[1][:13] for l in lines
                    if "subscription: created" in l and "subscription_id = sub-" in l]
            print(f"  {lbl}: a bell on this side's copy was created at (ms): {made}")
            # `matching = 0` on a files/ event is B's engine holding no
            # subscription that covers the write — a pattern or routing miss.
            for l in [l for l in eng if "processing event" not in l or "/files/" in l][-14:]:
                print(f"    {lbl} engine | {l[:400]}")
        checks["A's open app reloaded it (x-fs-changed)"] = bool(back) and int(notices or 0) > 0
        return report(checks, sa, sb)
    finally:
        for base, sid in ((A_BASE, sa), (B_BASE, sb)):
            try:
                rq(base, "DELETE", f"/session/{sid}")
            except Exception:
                pass


def report(checks, sa, sb):
    print("\n── doc-app round trip ─────────────────────────")
    for k, v in checks.items():
        print(f"   {'✅' if v else '❌'}  {k}")
    ok = bool(checks) and all(checks.values())
    # DOC_LOG_DUMP=<dir>: every browser log line, both sides, pass or fail —
    # the tail below keeps twelve filtered lines and drops the refusal's reason.
    dump = os.environ.get("DOC_LOG_DUMP", "").strip()
    if dump:
        os.makedirs(dump, exist_ok=True)
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            with open(os.path.join(dump, f"{lbl}.log"), "w") as f:
                f.write("\n".join(meet.log_lines(base, sid)))
        print(f"\n(full browser logs in {dump}/A.log, {dump}/B.log)")
    if not ok:
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            tail = [l for l in meet.log_lines(base, sid)
                    if any(k in l for k in ("folder-sync", "renew", "app-fs", "x-fs", "meet"))][-12:]
            print(f"\n[{lbl}] log tail:\n  " + "\n  ".join(l[:300] for l in tail))
    print(f"\nRESULT: {'PASS ✅ the whole sentence ran' if ok else 'FAIL ❌'}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
