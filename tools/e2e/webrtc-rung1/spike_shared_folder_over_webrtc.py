#!/usr/bin/env python3
"""SHARED FOLDER OVER WEBRTC — Files' *Shared with me*, end to end, in two real
browsers, in the order a person actually does it.

A and B meet at a name (the `spike_meet_then_chat.py` ladder, imported — same
harness, no second copy). Then, through the **Files window only** — no Shell,
no hand-built grant:

  3. B opens *Shared with me* BEFORE anything is shared: A is listed under
     "nothing shared". This is the precondition that makes phase 5 mean
     something — B's connection to A carries the handshake's grant, minted
     before any share existed.
  4. A makes a folder, puts a file in it, and shares it with B.
  5. B presses *Ask again* on the SAME connection and finds the folder. Without
     `connect:renew` (core §4.4, `entity-core-rust` `2cd27f9`) B is refused
     here forever (`B-104`) — a person can only share with a peer they are
     already connected to, so the refusal was the normal case, not an edge.
  6. B opens the folder: the file is listed, with its size.
  7. B saves the file: its bytes are read from A, and the window says so.

Then folder sync, `B-123`'s table in the order a person meets it (`B-122`):

  8. A turns on *Let them keep it in sync* — AFTER B connected, so B's grant
     has no `revision:fetch` until a renew (the road `share::policy_key_for`
     and core-rust's K-32 exist for).
  9. B asks again, opens the folder, presses *Keep on this peer*: the notice
     says up to date, and the folder is in B's My files, kept, current.
 10. A adds a file; B presses *Sync now*; it arrives.
 11. Both change that file while apart: B sees ONE conflict, its own version
     still in place; B keeps A's; the conflict goes.
 12. A deletes the first file; B syncs; it is gone on B (K-31).
 13. A goes away. B syncs: *kept, not current* — and B still saves the file,
     which reads ONLY B's own store.

Preconditions and runner: `rung1_repro.sh`, via `make e2e-webrtc-shared-folder`.
"""
import os, sys, time

import spike_meet_then_chat as meet
import spike_file_over_webrtc as filespike  # download prefs, click helper

A_BASE, B_BASE = meet.A_BASE, meet.B_BASE
ex = meet.ex

FOLDER = os.environ.get("SHARED_FOLDER_LABEL", "Holiday").strip()
NAME = os.environ.get("SHARED_FILE_NAME", "photo.bin").strip()
# > 2 × the 2 MiB FastCDC max chunk, so B's save walks several chunks (B-60).
SIZE = int(os.environ.get("SHARED_FILE_SIZE", "4500000") or 4500000)


def _files():
    """`w` = the last open File Manager window (the Files window's title), or null."""
    return meet._windows("File Manager") + "const w=out.length?out[out.length-1]:null;"


def q(sel):
    return _files() + f"if(!w)return null;const e=w.querySelector('{sel}');"


def exists(base, sid, sel):
    return bool(ex(base, sid, q(sel) + "return !!e;"))


def text(base, sid, sel):
    return ex(base, sid, q(sel) + "return e?e.textContent:'';") or ""


def click(base, sid, sel):
    return ex(base, sid, q(sel) + "if(!e)return 'no-el';e.click();return 'clicked';")


def poll(fn, budget, every=1.0):
    t0 = time.time()
    while time.time() - t0 < budget:
        v = fn()
        if v:
            return v
        time.sleep(every)
    return None


def open_files(base, sid, label):
    ex(base, sid, meet.spawn_script("File Manager"))
    ok = poll(lambda: ex(base, sid, _files() + "return !!w;"), 30)
    print(f"  {label}: File Manager window open: {bool(ok)}")
    return bool(ok)


# New folder is an inline form (B-131): the first call opens it, a later one
# fills the name and presses Create — so a caller polls for 'clicked'.
NEW_FOLDER = _files() + (
    "if(!w)return 'no-window';const [label]=arguments;"
    "const inp=w.querySelector('[data-field=\"files-new-folder-name\"]');"
    "if(inp){inp.value=label;inp.dispatchEvent(new Event('input'));"
    "const c=w.querySelector('[data-field=\"files-new-folder-create\"]');if(!c)return 'no-create';c.click();return 'clicked';}"
    "const b=w.querySelector('[data-field=\"files-new-folder\"]');"
    "if(!b)return 'no-btn';b.click();return 'opened';")

FOLDER_PATH = _files() + (
    "if(!w)return null;const [label]=arguments;"
    "for(const b of w.querySelectorAll('[data-field=\"files-folder\"]')){"
    "if(b.textContent.includes(label))return b.getAttribute('data-folder-path');}return null;")

# The picker's own input, assigned and `change`d — the point a real choice
# enters the app (the button opens a native dialog no harness can answer).
ADD_FILE = _files() + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [name,n]=arguments;const a=new Uint8Array(n);"
    "let x=0x9e3779b9;for(let i=0;i<n;i++){x=(Math.imul(x,1664525)+1013904223)>>>0;a[i]=x>>>24;}"
    "const f=new File([a],name,{type:'application/octet-stream'});"
    "const dt=new DataTransfer();dt.items.add(f);inp.files=dt.files;"
    "inp.dispatchEvent(new Event('change'));return 'sent';")

PICK_TARGET = _files() + (
    "if(!w)return 'no-window';const s=w.querySelector('[data-field=\"files-share-target\"] select')"
    "||w.querySelector('select[data-field=\"files-share-target\"]');"
    "if(!s)return 'no-select';const [pid]=arguments;"
    "if(![...s.options].some(o=>o.value===pid))return 'not-offered:'+[...s.options].map(o=>o.value).join(',');"
    "s.value=pid;s.dispatchEvent(new Event('change'));return 'picked';")


def main():
    node_peer = sys.argv[1]
    print(f"MODE={meet.MODE}   folder {FOLDER!r}, file {NAME} ({SIZE} bytes)")
    sa = meet.new_session(A_BASE)
    sb = meet.new_session(B_BASE)
    checks = {}
    try:
        if not (meet.wait_boot(A_BASE, sa, "A") and meet.wait_boot(B_BASE, sb, "B")):
            return 1

        # ── 1–2. meet: the ladder `spike_meet_then_chat.py` gates ─────────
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
        print(f"\n── 2. both `meet tag {meet.TAG}` ──────────────")
        for base, sid in ((A_BASE, sa), (B_BASE, sb)):
            meet.run_until(base, sid, f"meet tag {meet.TAG}",
                           meet.shell_says(base, sid, "meeting at"), tries=10)
        met = poll(lambda: pb in meet.met_ids(A_BASE, sa) and pa in meet.met_ids(B_BASE, sb), 45)
        checks["the two peers met"] = bool(met)
        if not met:
            print("\nRESULT: FAIL ❌ the meet did not introduce the two peers")
            return 1

        # ── 3. B looks BEFORE anything is shared ─────────────────────────
        print("\n── 3. B: Shared with me, before A shares ──────")
        open_files(B_BASE, sb, "B")
        click(B_BASE, sb, '[data-chip="shared-with-me"]')
        settled = poll(lambda: exists(B_BASE, sb, '[data-field="files-shared"]')
                       and not exists(B_BASE, sb, '[data-field="files-shared-asking"]'), 120)
        before_nothing = text(B_BASE, sb, '[data-field="files-shared-nothing"]')
        before_rows = exists(B_BASE, sb, '[data-field="files-shared-row"]')
        print(f"  settled={bool(settled)}  nothing-line={before_nothing!r}  rows={before_rows}")
        checks["before a share, B is told nothing is shared (not an empty list)"] = (
            bool(settled) and bool(before_nothing) and not before_rows)

        # ── 4. A makes a folder, adds a file, shares it with B ───────────
        print(f"\n── 4. A: folder {FOLDER!r}, file, share with B ─")
        open_files(A_BASE, sa, "A")
        click(A_BASE, sa, '[data-chip="my-files"]')
        poll(lambda: ex(A_BASE, sa, NEW_FOLDER, [FOLDER]) == "clicked", 20)
        folder_id = poll(lambda: ex(A_BASE, sa, FOLDER_PATH, [FOLDER]), 30)
        print(f"  folder id: {folder_id}")
        checks["A made the folder through the window"] = bool(folder_id)
        if not folder_id:
            return report(checks, sa, sb)
        click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{folder_id}"]')
        poll(lambda: exists(A_BASE, sa, '[data-field="files-folder-sharing"]'), 20)
        sent = poll(lambda: ex(A_BASE, sa, ADD_FILE, [NAME, SIZE]) == "sent", 20)
        added = poll(lambda: exists(A_BASE, sa, f'[data-field="files-row"][data-file-name="{NAME}"]'), 60)
        print(f"  picker driven: {bool(sent)}  row listed: {bool(added)}")
        checks["A put the file in the folder through the window"] = bool(added)
        picked = None
        for _ in range(30):
            picked = ex(A_BASE, sa, PICK_TARGET, [pb])
            if picked == "picked":
                break
            time.sleep(1)
        print(f"  share picker: {picked}")
        # The Share button carries `add|{selected}` AS RENDERED, so let the
        # pick repaint before pressing — or the press shares with whoever the
        # picker pointed at a frame ago.
        poll(lambda: ex(A_BASE, sa, q('[data-field="files-share-folder"]')
                        + "return !!e;") and True, 3)
        time.sleep(2)
        checks["the share picker offers B"] = picked == "picked"
        click(A_BASE, sa, '[data-field="files-share-folder"]')
        shared = poll(lambda: exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"]'), 30)
        print(f"  A's folder lists B as shared-with: {bool(shared)}")
        checks["A's folder says it is shared with B"] = bool(shared)

        # ── 5. B asks again, on the SAME connection ──────────────────────
        print("\n── 5. B: Ask again (connect:renew under it) ───")
        want = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{folder_id}"]'

        def found():
            if exists(B_BASE, sb, want):
                return True
            if not exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
                click(B_BASE, sb, '[data-field="files-shared-refresh"]')
            return False
        got = poll(found, 120, every=3)
        print(f"  folder listed for B: {bool(got)}  label={text(B_BASE, sb, want)!r}")
        if not got:
            for f in ("files-shared-nothing", "files-shared-away", "files-shared-faulted"):
                sel = '[data-field="' + f + '"]'
                print(f"    {f}: {text(B_BASE, sb, sel)!r}")
        checks["B finds the folder A shared after they connected (B-104)"] = bool(got)
        # Which connection carried B's requests: one B dialled, or one A dialled
        # and B accepted. Who dials after a meet is a race, and the two are
        # different roads for a renew — so every run says which it measured.
        accepted = any("dispatching over accepted inbound connection" in l
                       for l in meet.log_lines(B_BASE, sb))
        print(f"  B reached A over: {'the connection A dialled (accepted)' if accepted else 'a connection B dialled'}")
        checks["it is listed under the label A gave it"] = bool(got) and FOLDER in text(B_BASE, sb, want)
        if not got:
            return report(checks, sa, sb)

        # ── 6. B opens it ────────────────────────────────────────────────
        print("\n── 6. B: open the folder ──────────────────────")
        click(B_BASE, sb, want)
        row = f'[data-field="files-shared-file"][data-file-name="{NAME}"]'
        listed = poll(lambda: exists(B_BASE, sb, row), 60)
        print(f"  {NAME} listed: {bool(listed)}  row={text(B_BASE, sb, row)!r}")
        checks["B sees the file inside the shared folder"] = bool(listed)
        checks["the live note says the files are on A"] = bool(
            text(B_BASE, sb, '[data-field="files-shared-live-note"]'))

        # ── 7. B saves it — bytes from A ─────────────────────────────────
        print("\n── 7. B: Save to device ───────────────────────")
        click(B_BASE, sb, f'[data-field="files-shared-save"][data-file-name="{NAME}"]')
        said = poll(lambda: text(B_BASE, sb, '[data-field="files-notice"]'), 90)
        print(f"  notice: {said!r}")
        checks["B saved the file (its bytes came from A)"] = bool(said) and NAME in said and "fail" not in said.lower()
        if not all(checks.values()):
            return report(checks, sa, sb)
        return sync_phases(checks, sa, sb, pa, pb, folder_id)
    finally:
        for base, sid in ((A_BASE, sa), (B_BASE, sb)):
            try:  # phase 13 closes A on purpose; a second close is a 404
                meet.rq(base, "DELETE", f"/session/{sid}")
            except Exception:
                pass


NOTE = "notes.txt"
BACK = "from-b.txt"


def row_sel(name):
    return f'[data-field="files-row"][data-file-name="{name}"]'


def add_file(base, sid, name, size, label):
    sent = poll(lambda: ex(base, sid, ADD_FILE, [name, size]) == "sent", 20)
    print(f"  {label}: picker driven for {name} ({size} B): {bool(sent)}")
    return bool(sent)


def notice(base, sid):
    return text(base, sid, '[data-field="files-notice"]')


def kept_state(base, sid):
    return ex(base, sid, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-kept-state'):null;")


def sync_until(base, sid, cond, budget=90, label=""):
    """Press *Sync now* until `cond()` holds — a press while a background sync
    runs is a no-op by design (one sync per folder), so the loop re-presses."""
    t0 = time.time()
    while time.time() - t0 < budget:
        if cond():
            print(f"  {label} at t={time.time() - t0:.1f}s")
            return True
        click(base, sid, '[data-field="files-sync-now"]')
        time.sleep(3)
    print(f"  {label}: NOT within {budget}s — kept-state={kept_state(base, sid)!r} notice={notice(base, sid)!r}")
    return False


def sync_phases(checks, sa, sb, pa, pb, folder_id):
    # ── 8. A allows syncing, after B connected ───────────────────────
    print("\n── 8. A: Let them keep it in sync ─────────────")
    click(A_BASE, sa, '[data-field="files-share-sync-toggle"]')
    on = poll(lambda: exists(A_BASE, sa, '[data-field="files-share-sync"][data-syncable="on"]'), 30)
    print(f"  A's folder says syncing is allowed: {bool(on)}  notice={notice(A_BASE, sa)!r}")
    checks["A allowed syncing after B connected"] = bool(on)
    if not on:
        return report(checks, sa, sb)

    # ── 9. B keeps it ────────────────────────────────────────────────
    print("\n── 9. B: Keep on this peer ────────────────────")
    want = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{folder_id}"]'

    def keep_offered():
        if exists(B_BASE, sb, '[data-field="files-shared-keep"]'):
            return True
        # The list caches what A said; ask again so `versions` is current.
        # Each control appears a frame after the press that reveals it.
        click(B_BASE, sb, '[data-field="files-shared-back"]')
        if not poll(lambda: exists(B_BASE, sb, '[data-field="files-shared-refresh"]'), 10, every=0.5):
            return False
        click(B_BASE, sb, '[data-field="files-shared-refresh"]')
        poll(lambda: exists(B_BASE, sb, '[data-field="files-shared-asking"]'), 3, every=0.25)
        poll(lambda: not exists(B_BASE, sb, '[data-field="files-shared-asking"]'), 60)
        if poll(lambda: exists(B_BASE, sb, want), 15):
            click(B_BASE, sb, want)
            poll(lambda: exists(B_BASE, sb, '[data-field="files-shared-file"]'), 20)
        return exists(B_BASE, sb, '[data-field="files-shared-keep"]')
    offered = poll(keep_offered, 120, every=3)
    print(f"  Keep offered: {bool(offered)}")
    checks["B is offered Keep on this peer once A allows it"] = bool(offered)
    if not offered:
        live_only = text(B_BASE, sb, '[data-field="files-shared-live-only"]')
        print(f"    live-only line: {live_only!r}")
        return report(checks, sa, sb)
    click(B_BASE, sb, '[data-field="files-shared-keep"]')
    said = poll(lambda: (lambda n: n if n and "Keeping" not in n else None)(notice(B_BASE, sb)), 120)
    print(f"  notice: {said!r}")
    checks["keeping it says up to date (bytes held, pull landed)"] = bool(said) and "up to date" in said
    if not checks["keeping it says up to date (bytes held, pull landed)"]:
        return report(checks, sa, sb)

    click(B_BASE, sb, '[data-chip="my-files"]')
    kept_id = poll(lambda: ex(B_BASE, sb, FOLDER_PATH, [FOLDER]), 30)
    print(f"  B's own folder id for {FOLDER!r}: {kept_id}  (A's is {folder_id})")
    checks["the kept folder is in B's My files, under a NEW id (B-114)"] = bool(kept_id) and kept_id != folder_id
    if not kept_id:
        return report(checks, sa, sb)
    click(B_BASE, sb, f'[data-field="files-folder"][data-folder-path="{kept_id}"]')
    current = poll(lambda: kept_state(B_BASE, sb) == "current" and exists(B_BASE, sb, row_sel(NAME)), 60)
    print(f"  kept-state={kept_state(B_BASE, sb)!r}  {NAME} listed={exists(B_BASE, sb, row_sel(NAME))}")
    checks["B's folder is kept and current, with A's file in it"] = bool(current)

    # ── 10. A adds a file; B syncs ───────────────────────────────────
    print(f"\n── 10. A adds {NOTE}; B syncs ──────────────────")
    add_file(A_BASE, sa, NOTE, 1000, "A")
    poll(lambda: exists(A_BASE, sa, row_sel(NOTE)), 60)
    arrived = sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, row_sel(NOTE)), label=f"{NOTE} on B")
    checks["a file A added arrives on B"] = arrived

    # ── 11. Both change it while apart ───────────────────────────────
    print(f"\n── 11. both change {NOTE} ───────────────────────")
    add_file(B_BASE, sb, NOTE, 3000, "B")
    time.sleep(3)
    add_file(A_BASE, sa, NOTE, 5000, "A")
    time.sleep(3)
    conflict = f'[data-field="files-conflict"][data-file-name="{NOTE}"]'
    raised = sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, conflict), label="conflict on B")
    n_conf = ex(B_BASE, sb, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
    print(f"  conflicts on B: {n_conf}  row text={text(B_BASE, sb, conflict)!r}")
    checks["an edit on both sides surfaces as ONE conflict on B"] = raised and n_conf == "1"
    if not raised:
        # No conflict is one of two very different things: the edits were
        # ordered (one side synced the other's before editing — no loss), or
        # one was silently overwritten (a release blocker). Say which.
        for side, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
            print(f"  {side}'s {NOTE} row: {text(base, sid, row_sel(NOTE))!r}")
            keep = ("folder-sync: pulled", "folder-sync: following", "files: placed")
            for l in [l for l in meet.log_lines(base, sid) if any(k in l for k in keep) and "already_in_sync" not in l][-12:]:
                print(f"    {side} @edit: {l[:900]}")
    if raised:
        # ⛔ While B's conflict is OPEN, A syncs from B. B's head is now the
        # kernel's merge version, holding B's side of the conflicted file as
        # its provisional content; a person does not pick in 3 s, and A's
        # follow-back runs every 30 s. A must still have A's own edit after it.
        a_size = lambda: text(A_BASE, sa, row_sel(NOTE)) or ""
        flipped = sync_until(A_BASE, sa, lambda: "4.9 KB" not in a_size(), budget=40,
                             label=f"A's {NOTE} replaced while B's conflict is open")
        print(f"  A's {NOTE} with B's conflict open: {a_size()!r:.60}")
        checks["while B's conflict is open, A keeps its own edit"] = not flipped
        click(B_BASE, sb, conflict + ' [data-field="files-conflict-theirs"]')
        gone = poll(lambda: not exists(B_BASE, sb, conflict), 60)
        print(f"  after keeping A's: conflict gone={bool(gone)}  notice={notice(B_BASE, sb)!r}")
        checks["keeping A's version settles the conflict"] = bool(gone) and "Couldn" not in (notice(B_BASE, sb) or "")

    # ── 12. A deletes the first file ─────────────────────────────────
    print(f"\n── 12. A deletes {NAME} ────────────────────────")
    click(A_BASE, sa, row_sel(NAME) + ' [data-field="files-remove"]')
    # Delete asks inline (B-131): press the form's own Delete.
    poll(lambda: click(A_BASE, sa, '[data-field="files-delete-confirm"]') == "clicked", 10)
    removed_a = poll(lambda: not exists(A_BASE, sa, row_sel(NAME)), 30)
    print(f"  gone on A: {bool(removed_a)}")
    travelled = sync_until(B_BASE, sb, lambda: not exists(B_BASE, sb, row_sel(NAME)), label=f"{NAME} gone on B")
    checks["a delete on A travels to B (K-31)"] = bool(removed_a) and travelled

    # ── 12b. B adds a file; it comes back to A (two-way) ─────────────
    # No press on A: A's background job finds B's copy of A's folder (B's
    # share-back, `copy_of`), checks A let B sync it, and pulls it — so this
    # waits on A's own timer (30 s), with a budget for two rounds of it.
    print(f"\n── 12b. B adds {BACK}; it comes back to A ──────")
    add_file(B_BASE, sb, BACK, 1200, "B")
    poll(lambda: exists(B_BASE, sb, row_sel(BACK)), 60)
    back = poll(lambda: exists(A_BASE, sa, row_sel(BACK)), 150, every=3)
    a_conf = ex(A_BASE, sa, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
    print(f"  {BACK} on A: {bool(back)}  A's kept card: state={kept_state(A_BASE, sa)!r} conflicts={a_conf!r}")
    checks["a file B added comes back to A (two-way)"] = bool(back)
    if not back:
        for side, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
            tail = [l for l in meet.log_lines(base, sid) if "folder-sync" in l or "renew" in l][-12:]
            print(f"    {side}'s folder-sync log tail:")
            for l in tail:
                print(f"      {l[:300]}")

    # ── 13. A goes away ──────────────────────────────────────────────
    print("\n── 13. A goes away; B still has everything ────")
    meet.rq(A_BASE, "DELETE", f"/session/{sa}")
    away = sync_until(B_BASE, sb, lambda: kept_state(B_BASE, sb) == "away", budget=180, label="kept, not current")
    status_line = text(B_BASE, sb, '[data-field="files-kept-status"]')
    print(f"  status line: {status_line!r}")
    checks["with A gone, B's folder is kept-not-current (never 'up to date')"] = away
    click(B_BASE, sb, row_sel(NOTE) + ' [data-field="files-save"]')
    # A successful save draws nothing; a failed one draws `ft-offer-status`.
    # So wait for either the success log line or a visible failure.
    def save_outcome():
        failed = text(B_BASE, sb, '[data-field="ft-offer-status"]')
        if failed and "\u2014" not in failed and "—" not in failed:
            return "failed: " + failed
        hit = [l for l in meet.log_lines(B_BASE, sb) if "saved to this device" in l and NOTE in l]
        return "saved" if hit else None
    outcome = poll(save_outcome, 60)
    print(f"  save outcome: {outcome!r}")
    checks["B saves the file with A gone (its bytes are B's own)"] = outcome == "saved"
    return report(checks, None, sb)  # A's session was deleted above


def report(checks, sa, sb):
    print("\n── shared-folder-over-webrtc gate ────────────")
    for k, v in checks.items():
        print(f"   {'✅' if v else '❌'}  {k}")
    ok = bool(checks) and all(checks.values())
    if not ok:
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            if sid is None:  # this session was closed on purpose (phase 13)
                continue
            tail = [l for l in meet.log_lines(base, sid) if "renew" in l or "shared-with-me" in l or "folder-sync" in l][-10:]
            print(f"\n[{lbl}] renew/shared log lines:\n  " + "\n  ".join(l[:300] for l in tail))
    print(f"\nRESULT: {'PASS ✅ a folder shared after connecting was found, opened, saved, kept, and stayed in sync' if ok else 'FAIL ❌'}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
