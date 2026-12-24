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
 11. Both change that text file while apart: ONE conflict, on whichever side
     pulled first (usually B, not always — the step finds it); while it is
     open the other side keeps its own edit, or holds it in its own conflict
     and the file's row links there (`B-135` §2, `B-372`); *Compare*
     shows both versions line by line; that side keeps BOTH; both files reach
     the other (`B-136`).
 12. A deletes the first file; B syncs; it is gone on B (K-31).
 13. A goes away. B syncs: *kept, not current* — and B still saves the file,
     which reads ONLY B's own store.

Or, with `SHARE_WITHDRAW` set, after 7 the WITHDRAWAL instead (`B-164`'s browser gate,
via `make e2e-webrtc-share-withdrawal`):

 W1. A adds a second file; B re-opens the folder and lists it on the token it holds.
 W2. A presses *Stop sharing* for B, and is told it stopped. With
     `SHARE_WITHDRAW=reload`, A's page is reloaded straight after the press, so
     the reconcile's pass is cut and the next boot's pass must finish it. With
     `SHARE_WITHDRAW=hidden`, A's app tab goes to the background straight after
     the press (a regression row, not the duty clock's gate: see SYNC_HIDDEN).
 W3. B saves the second file from the listing it already has, on the token it
     already holds: refused (`system/capability:revoke`, not the token's 1 h ttl).
     Skipped under `reload`: A's reload ends the connection and its token with it.
 W4. B asks again (`connect:renew`): A answers, and the folder is not listed.

Preconditions and runner: `rung1_repro.sh`, via `make e2e-webrtc-shared-folder`.
"""
import os, sys, time

import spike_meet_then_chat as meet
import spike_file_over_webrtc as filespike  # download prefs, click helper
import hand_run  # B-227 slice 4: HAND_RUN=1 (`make hand-run`); inert otherwise

A_BASE, B_BASE = meet.A_BASE, meet.B_BASE
ex = meet.ex

FOLDER = os.environ.get("SHARED_FOLDER_LABEL", "Holiday").strip()
NAME = os.environ.get("SHARED_FILE_NAME", "photo.bin").strip()
# > 2 × the 2 MiB FastCDC max chunk, so B's save walks several chunks (B-60).
SIZE = int(os.environ.get("SHARED_FILE_SIZE", "4500000") or 4500000)
# B-123 "many small files": N files picked in ONE choice on A, then a tenth of
# them changed. 0 (the default) skips the phase, so the standard run is unchanged.
MANY = int(os.environ.get("MANY_FILES", "0") or 0)
# B-148: stop after A's upload of the MANY files (no sync to B) — the upload is
# the measurement, and B's sync of thousands is its own, much longer, run.
UPLOAD_ONLY = os.environ.get("UPLOAD_ONLY", "") not in ("", "0")
# B-123 "owner reloads / connection drops mid-sync": 1 runs phases 12c–12d.
MID_SYNC = os.environ.get("MID_SYNC", "") not in ("", "0")
# B-164: "" runs the sync phases; "1" the withdrawal; "reload" the withdrawal
# with A's page reloaded straight after the press.
WITHDRAW = os.environ.get("SHARE_WITHDRAW", "").strip()
# "reload-control": the same reload with NO press — does B reach A again at all?
# "hidden": A's tab goes to the background straight after the press. ⚠ NOT a
# duty-clock gate — measured: with the clock unarmed it still passes, because
# the frame after the press spawns the pass before the tab hides, and a spawned
# pass runs to completion without frames. It is a regression row (a withdrawal
# pressed just before a tab switch still ends access). The clock's gate is
# SYNC_HIDDEN, below: work that STARTS while the tab is hidden.
if WITHDRAW not in ("", "0", "1", "reload", "reload-control", "hidden"):
    sys.exit(f"SHARE_WITHDRAW={WITHDRAW!r}: expected 1, reload, reload-control or hidden")
WITHDRAW = "" if WITHDRAW == "0" else WITHDRAW
# ⭐ SYNC_HIDDEN=1: after B keeps A's folder (9), B's app tab goes to the
# background and A adds a file; B must PULL it while hidden. Only the duty
# clock (`domain::peer_duties`) can start that sync: requestAnimationFrame does
# not run in a hidden tab, and a sync is started by a tick, not by the doorbell.
# ⛔ RUN IT WITH ENGINE_B=chrome. Firefox throttles a hidden tab's frames but
# does not stop them, so on Firefox it passes with the clock unarmed (measured
# twice). Chromium stops them: falsified at (383f9cc2, ef620b9) by unarming the
# clock (`start.rs`), and exactly this one check went red.
SYNC_HIDDEN = os.environ.get("SYNC_HIDDEN", "").strip() not in ("", "0")
# ⭐ B-292: under SHARE_WITHDRAW=1, A shares a SECOND folder with B before Stop sharing
# (W1b), and W4 must still find it. Core `-E` E1 refuses a renew naming a revoked
# token, and the withdrawal revokes exactly the token B holds — so "A answers, the
# folder is gone" alone cannot tell a fresh grant from a session refused for good:
# both draw *nothing shared*. The share that was NOT withdrawn is the discriminator.
KEEP = os.environ.get("SHARED_KEEP_LABEL", "Work").strip()
# ⭐ SOAK_ROUNDS=N (arch `-28-h` A-28h-5, the accumulation smoke test): after B
# keeps A's folder (9), N rounds of SOAK_FILES new files AND one rewritten file
# on EACH side, at once. Each round records how long both took to hold every
# file (unpressed first, then Sync now) and samples both pages: wasm, in use,
# peak, the store, and the subscription registry. The shape over the rounds is
# the result: a count that climbs and does not come back is the finding.
SOAK_ROUNDS = int(os.environ.get("SOAK_ROUNDS", "0") or 0)
# ⭐ AWAY_CUT=pause|away (B-205, AUDIT-2026-12-07-d §6): after B keeps A's folder
# (9), B goes away — `podman pause` (the link drops, the page keeps its windows)
# or about:blank and back (a reload) — A adds a file while B is gone, B returns,
# and **nobody presses Sync now or writes again**. Records whether the file
# arrives and how long it takes. A census cell, not a gate: it ends in one
# `CENSUS surface=folder …` line. AWAY_S (150) · CONVERGE_BUDGET_S (300).
AWAY_CUT = os.environ.get("AWAY_CUT", "").strip().lower()
if AWAY_CUT not in ("", "pause", "away"):
    sys.exit(f"AWAY_CUT={AWAY_CUT!r}: expected pause or away")
AWAY_S = int(os.environ.get("AWAY_S", "150") or 150)
CONVERGE_BUDGET_S = int(os.environ.get("CONVERGE_BUDGET_S", "300") or 300)
SOAK_FILES = int(os.environ.get("SOAK_FILES", "5") or 5)
LATE = "after.bin"
# Several files just under the 16 MiB ceiling, picked at once: one alone syncs in
# under a second on the rig's link, and the cut then lands AFTER the sync
# (measured 2026-11-13), which tests nothing.
BIG_SIZE = int(os.environ.get("MID_SYNC_SIZE", "15000000") or 15000000)
BIG_COUNT = int(os.environ.get("MID_SYNC_FILES", "4") or 4)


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


# Sessions a long wait on ONE browser must keep alive: the grid ends a session
# idle for 300 s, and a slow sync on B is exactly 300 s of not talking to A
# (measured 2026-11-13: A "timed out due to inactivity" mid-run, MANY_FILES=1000).
KEEPALIVE = []


def poll(fn, budget, every=1.0):
    t0 = last = time.time()
    while time.time() - t0 < budget:
        v = fn()
        if v:
            return v
        if time.time() - last > 60:
            for base, sid in KEEPALIVE:
                try:
                    ex(base, sid, "return 1;")
                except Exception:
                    pass
            last = time.time()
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

# A TEXT file of exactly n bytes: a first line naming who wrote it, then
# numbered lines both writers share — so a conflict between two of these
# compares line by line (B-136), not by size.
ADD_TEXT = _files() + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [name,n,who]=arguments;let t=who+' edited this\\n';"
    "for(let i=0;t.length<n;i++){t+='line '+i+'\\n';}t=t.slice(0,n);"
    "const f=new File([t],name,{type:'text/plain'});"
    "const dt=new DataTransfer();dt.items.add(f);inp.files=dt.files;"
    "inp.dispatchEvent(new Event('change'));return 'sent';")

# N files of varied size in ONE `change` — a person picking a folder's worth
# at once (`Pick::Many`). Content is seeded per (name, round), so round 2
# changes every byte of the files it touches.
ADD_MANY = _files() + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [names,round]=arguments;const dt=new DataTransfer();"
    "names.forEach((name,k)=>{const i0=parseInt((name.match(/(\d+)\.txt$/)||[])[1],10);const kk=isNaN(i0)?k:i0;const n=200+((kk*997)%3800)+(round-1)*1500;let t=name+' round '+round+'\\n';"
    "for(let i=0;t.length<n;i++){t+='r'+round+' line '+i+'\\n';}"
    "dt.items.add(new File([t.slice(0,n)],name,{type:'text/plain'}));});"
    "inp.files=dt.files;inp.dispatchEvent(new Event('change'));return 'sent';")

# ⚠ The size is keyed by the file's own INDEX (from its name), not its place in
# this pick: 10c re-picks every tenth file, and a per-pick k gave small-0730 2210
# bytes then 2281 — both "2.2 KB", so the row read unchanged and 10c waited out its
# whole 2090 s budget on a file that had arrived (2026-11-13). Now round 2 is
# always round 1 + 1500 bytes.
# {name: row text} for every listed file whose name starts with the prefix.
ROWS_WITH = _files() + (
    "if(!w)return {};const [pre]=arguments;const o={};"
    "for(const r of w.querySelectorAll('[data-field=\"files-row\"]')){"
    "const n=r.getAttribute('data-file-name')||'';if(n.startsWith(pre))o[n]=r.textContent;}return o;")

# Several binary files of n bytes each, in ONE pick, content seeded by NAME — a
# per-index seed made the second batch byte-identical to the first, so B already
# held every chunk and the "sync" the cut was aimed at moved four records.
ADD_BIG = _files() + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [names,n]=arguments;const dt=new DataTransfer();"
    "names.forEach((name,k)=>{const a=new Uint8Array(n);let x=0x9e3779b9;"
    "for(const ch of name){x=(Math.imul(x^ch.charCodeAt(0),16777619))>>>0;}"
    "for(let i=0;i<n;i++){x=(Math.imul(x,1664525)+1013904223)>>>0;a[i]=x>>>24;}"
    "dt.items.add(new File([a],name,{type:'application/octet-stream'}));});"
    "inp.files=dt.files;inp.dispatchEvent(new Event('change'));return 'sent';")

PICK_TARGET = _files() + (
    "if(!w)return 'no-window';const s=w.querySelector('[data-field=\"files-share-target\"] select')"
    "||w.querySelector('select[data-field=\"files-share-target\"]');"
    "if(!s)return 'no-select';const [pid]=arguments;"
    "if(![...s.options].some(o=>o.value===pid))return 'not-offered:'+[...s.options].map(o=>o.value).join(',');"
    "s.value=pid;s.dispatchEvent(new Event('change'));return 'picked';")

# ⭐ A person's role, on their own row (11-29 (b)): *Can edit* is `edit|{pid}`.
PICK_ROLE = _files() + (
    "if(!w)return 'no-window';const [pid,role]=arguments;"
    "const s=w.querySelector('[data-field=\"files-shared-with-row\"][data-peer=\"'+pid+'\"] select[data-field=\"files-share-role\"]');"
    "if(!s)return 'no-select';s.value=role+'|'+pid;s.dispatchEvent(new Event('change'));return 'picked';")


def main():
    node_peer = sys.argv[1]
    print(f"MODE={meet.MODE}   folder {FOLDER!r}, file {NAME} ({SIZE} bytes)")
    sa = meet.new_session(A_BASE)
    sb = meet.new_session(B_BASE)
    checks = {}
    KEEPALIVE[:] = [(A_BASE, sa), (B_BASE, sb)]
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
        if hand_run.ON:
            time.sleep(5)  # the boot's own background reads, not a frame
            hand_run.h0_boot_log(checks, sa, sb)
            if hand_run.STOP == "boot":
                return report(checks, sa, sb)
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
        hand_run.shot(A_BASE, sa, "A-folder-shared-with-B", '[data-field="files-folder-sharing"]')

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
        hand_run.shot(B_BASE, sb, "B-shared-with-me", '[data-field="files-shared"]')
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
        hand_run.shot(B_BASE, sb, "B-shared-folder-open")

        # ── 7. B saves it — bytes from A ─────────────────────────────────
        print("\n── 7. B: Save to device ───────────────────────")
        click(B_BASE, sb, f'[data-field="files-shared-save"][data-file-name="{NAME}"]')
        said = poll(lambda: text(B_BASE, sb, '[data-field="files-notice"]'), 90)
        print(f"  notice: {said!r}")
        checks["B saved the file (its bytes came from A)"] = bool(said) and NAME in said and "fail" not in said.lower()
        if not all(checks.values()):
            return report(checks, sa, sb)
        if WITHDRAW:
            return withdraw_phases(checks, sa, sb, pa, pb, folder_id)
        return sync_phases(checks, sa, sb, pa, pb, folder_id)
    finally:
        for base, sid in ((A_BASE, sa), (B_BASE, sb)):
            try:  # phase 13 closes A on purpose; a second close is a 404
                meet.rq(base, "DELETE", f"/session/{sid}")
            except Exception:
                pass


NOTE = "notes.txt"
COPY = "notes (conflict copy).txt"  # folder_sync::conflict_copy_name, en
BACK = "from-b.txt"


def row_sel(name):
    return f'[data-field="files-row"][data-file-name="{name}"]'


def add_file(base, sid, name, size, label):
    sent = poll(lambda: ex(base, sid, ADD_FILE, [name, size]) == "sent", 20)
    print(f"  {label}: picker driven for {name} ({size} B): {bool(sent)}")
    return bool(sent)


def add_text(base, sid, name, size, label):
    sent = poll(lambda: ex(base, sid, ADD_TEXT, [name, size, label]) == "sent", 20)
    print(f"  {label}: picker driven for {name} (text, {size} B): {bool(sent)}")
    return bool(sent)


def edit_both(sa, sb, name, a_size, b_size):
    """Both peers change `name` AT ONCE — two threads, one per browser.

    ⛔ A sleep between the two edits is no longer *both changed it*: with the
    doorbell (`B-152`) B's edit reached A 0.4 s after it was written (measured
    2026-11-14), so an A edit 2 s later was a plain edit ON TOP of B's — a fast
    forward, no pair, no conflict, and phases 11/12k waited out their budget on a
    premise that had expired (`D26`). Fired together, neither side can have
    pulled the other's before writing its own."""
    import threading
    out = {}
    def go(key, base, sid, size, who):
        out[key] = bool(poll(lambda: ex(base, sid, ADD_TEXT, [name, size, who]) == "sent", 20))
    ts = [threading.Thread(target=go, args=("A", A_BASE, sa, a_size, "A")),
          threading.Thread(target=go, args=("B", B_BASE, sb, b_size, "B"))]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    print(f"  both edited {name} at once: A ({a_size} B) {out.get('A')}  B ({b_size} B) {out.get('B')}")
    return out.get("A") and out.get("B")


def notice(base, sid):
    return text(base, sid, '[data-field="files-notice"]')


def kept_state(base, sid):
    return ex(base, sid, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-kept-state'):null;")


def sync_until(base, sid, cond, budget=90, label=""):
    """Press *Sync now* until `cond()` holds — a press while a background sync
    runs is a no-op by design (one sync per folder), so the loop re-presses."""
    catch_errors(base, sid)
    t0 = time.time()
    while time.time() - t0 < budget:
        if cond():
            print(f"  {label} at t={time.time() - t0:.1f}s")
            return True
        click(base, sid, '[data-field="files-sync-now"]')
        time.sleep(3)
        for kb, ks in KEEPALIVE:
            if (kb, ks) != (base, sid):
                try:
                    ex(kb, ks, "return 1;")
                except Exception:
                    pass
    print(f"  {label}: NOT within {budget}s — kept-state={kept_state(base, sid)!r} notice={notice(base, sid)!r}")
    stalled(base, sid)
    return False


def catch_errors(base, sid):
    """An exception thrown out of an event handler never reaches the console
    capture (it wraps `console.*` only), so a dropped closure is invisible to
    `log_lines`. Idempotent; lost on a reload, which `stalled` then shows as None."""
    ex(base, sid, "if(!window.__spike_errors){window.__spike_errors=[];"
       "window.addEventListener('error',e=>window.__spike_errors.push(new Date().toISOString().slice(11,23)+' '+String(e.message)+' @'+(e.filename||'')+':'+(e.lineno||'')+' stack='+String((e.error&&e.error.stack)||'').slice(0,1500)));"
       "window.addEventListener('unhandledrejection',e=>window.__spike_errors.push('rejection: '+String(e.reason)));}"
       "return 1;")


STALL_NEEDLES = ("folder-sync", "doorbell", "closure", "panicked", "unreachable", '"level":"error"', '"level":"warn"')


def stalled(base, sid, n=40):
    """Why a sync_until gave up, from the page: is *Sync now* live, and what did
    folder-sync / the doorbell / a dropped closure say last. The checks table
    alone cannot tell a sync that never ran from one that ran and said nothing."""
    btn = ex(base, sid, q('[data-field="files-sync-now"]') +
             "return e?{text:e.textContent,disabled:e.disabled,busy:e.getAttribute('aria-busy')}:null;")
    print(f"    sync-now: {btn!r}")
    # Is the window rebuilding at all? Tag the card, give it a reason to redraw,
    # and see whether the tagged node is still the one on the page.
    ex(base, sid, q('[data-field="files-kept"]') + "if(e)e.__spike_tag=1;return 1;")
    click(base, sid, '[data-field="files-sync-now"]')
    time.sleep(5)
    same = ex(base, sid, q('[data-field="files-kept"]') + "return e?!!e.__spike_tag:null;")
    print(f"    the kept card was {'NOT rebuilt' if same else 'rebuilt' if same is False else 'absent'} in 5 s"
          f" (page time {ex(base, sid, 'return new Date().toISOString().slice(11,23);')})")
    hits = [l for l in meet.log_lines(base, sid) if any(k in l for k in STALL_NEEDLES)]
    errs = ex(base, sid, "return window.__spike_errors||null;")
    print(f"    uncaught on the page since the first sync_until: {errs!r:.1200}")
    print(f"    last {min(n, len(hits))} of {len(hits)} folder-sync/doorbell/closure/error lines:")
    for l in hits[-n:]:
        print(f"      {l[:400]}")


def rows_with(base, sid, pre):
    return ex(base, sid, ROWS_WITH, [pre]) or {}


def many_small_files(checks, sa, sb):
    """B-123: many small files, then a change to a tenth of them. Passes on
    convergence, not speed — but prints the times, and the slowest round trip
    to B's page while B syncs, so a frozen tab is visible as a number."""
    pre = "small-"
    names = [f"{pre}{i:04d}.txt" for i in range(MANY)]
    print(f"\n── 10b. A adds {MANY} small files in one pick; B syncs ─")
    t0 = time.time()
    sent = poll(lambda: ex(A_BASE, sa, ADD_MANY, [names, 1]) == "sent", 20)
    # ⭐ B-148: a pick over 500 files is put to the person first, inline.
    if MANY > 500:
        asked = poll(lambda: exists(A_BASE, sa, '[data-field="files-upload-go"]'), 20)
        checks[f"a pick of {MANY} files is asked about before it starts"] = bool(asked)
        click(A_BASE, sa, '[data-field="files-upload-go"]')
    worst_a = [0.0]
    saw_progress = [False]

    def a_listed():
        t = time.time()
        n = len(rows_with(A_BASE, sa, pre))
        saw_progress[0] = saw_progress[0] or exists(A_BASE, sa, '[data-field="files-upload-progress"]')
        worst_a[0] = max(worst_a[0], time.time() - t)
        return n == MANY

    on_a = poll(a_listed, 60 + MANY)
    t_a = time.time() - t0
    print(f"  picker driven: {bool(sent)}  all {MANY} listed on A: {bool(on_a)} in {t_a:.1f}s"
          f"  progress shown: {saw_progress[0]}  slowest page round trip on A: {worst_a[0]:.2f}s"
          f"  notice: {notice(A_BASE, sa)!r}")
    checks[f"A placed {MANY} small files from one pick"] = bool(on_a)
    # A frozen tab (the operator's crash: audio stopped) shows as a long round trip.
    checks["A's page stays responsive while it uploads them (< 2 s)"] = worst_a[0] < 2.0
    if not on_a:
        print(f"    listed on A: {len(rows_with(A_BASE, sa, pre))}")
        return
    if UPLOAD_ONLY:
        return

    worst = [0.0]

    def all_on_b(want):
        t = time.time()
        rows = rows_with(B_BASE, sb, pre)
        worst[0] = max(worst[0], time.time() - t)
        return want(rows)

    budget = 90 + 2 * MANY
    # A row is drawn when the RECORD lands (the pull); its BYTES come in the
    # pass after it. So arrival is: all listed, that sync over, and the card
    # *current* — which `Status::kept` says only once every file is held.
    t0 = time.time()
    listed = sync_until(B_BASE, sb, lambda: all_on_b(lambda r: len(r) == MANY), budget=budget,
                        label=f"all {MANY} listed on B")
    t_listed = time.time() - t0
    held = poll(lambda: all_on_b(lambda r: len(r) == MANY) and not syncing(B_BASE, sb)
                and kept_state(B_BASE, sb) == "current", budget, every=1.0)
    t_b = time.time() - t0
    have = rows_with(B_BASE, sb, pre)
    print(f"  on B: {len(have)}/{MANY} listed at {t_listed:.1f}s, all held at {t_b:.1f}s"
          f"  state={kept_state(B_BASE, sb)!r}  slowest page round trip on B: {worst[0]:.2f}s")
    got = bool(listed) and bool(held)
    checks[f"all {MANY} small files arrive on B, bytes held"] = got
    # A frozen tab would show here as a multi-second round trip to the page.
    checks["B's page stays responsive while it syncs them (< 5 s)"] = worst[0] < 5.0
    if not got:
        return

    changed = names[::10]
    print(f"\n── 10c. A changes {len(changed)} of them; B syncs ─")
    before = {n: have[n] for n in changed}
    worst[0] = 0.0
    sent = poll(lambda: ex(A_BASE, sa, ADD_MANY, [changed, 2]) == "sent", 20)
    poll(lambda: all(rows_with(A_BASE, sa, pre).get(n) != have.get(n) for n in changed), 60)
    t0 = time.time()
    moved = sync_until(B_BASE, sb, lambda: all_on_b(
        lambda r: len(r) == MANY and all(r.get(n) != before[n] for n in changed)), budget=budget,
        label=f"{len(changed)} changes listed on B")
    moved = moved and poll(lambda: not syncing(B_BASE, sb) and kept_state(B_BASE, sb) == "current", budget)
    after = rows_with(B_BASE, sb, pre)
    stale = [n for n in changed if after.get(n) == before[n]]
    print(f"  in {time.time() - t0:.1f}s; unchanged on B: {stale[:5]}{'…' if len(stale) > 5 else ''}"
          f"  count on B: {len(after)}  slowest page round trip: {worst[0]:.2f}s")
    checks[f"{len(changed)} changed files arrive changed on B, bytes held, none lost"] = bool(moved)


BIG1 = "big-a-drops.bin"
BIG2 = "big-b-reloads.bin"
# The pick is BIG_COUNT files; BIG1/BIG2 is the first of each, and the check
# covers all of them.
def bigs(first):
    stem = first[:-4]
    return [first] + [f"{stem}-{i}.bin" for i in range(1, BIG_COUNT)]


def mark_departure(why):
    """The rig's §11.5 split (B-135 §3): the node-log line count at the FIRST
    deliberate cut of a peer. Later calls keep the first mark."""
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


def syncing(base, sid):
    return bool(ex(base, sid, q('[data-field="files-sync-now"]') + "return !!(e&&e.hasAttribute('disabled'));"))


def open_folder(base, sid, label, folder):
    """After a reload: Files, My files, the folder — each a frame after the last."""
    open_files(base, sid, label)
    poll(lambda: click(base, sid, '[data-chip="my-files"]') == "clicked", 20)
    sel = f'[data-field="files-folder"][data-folder-path="{folder}"]'
    poll(lambda: click(base, sid, sel) == "clicked", 30)
    return poll(lambda: exists(base, sid, '[data-field="files-folder-sharing"]')
                or exists(base, sid, '[data-field="files-kept"]'), 30)


def kept_status(base, sid):
    return text(base, sid, '[data-field="files-kept-status"]')


def start_sync_then(sb, base_cut, sid_cut, label_cut, names):
    """Cut `label_cut` the moment B is seen syncing `names` in — whichever
    started it, *Sync now* or B's own 30 s job (which otherwise gets there first
    while A is still placing 60 MB: measured 2026-11-13). Returns whether the cut
    landed WHILE B was syncing and before B held them all; a cut after that
    tests nothing, and the caller's check says so rather than pass."""
    t0 = last_press = time.time()
    began = False
    while time.time() - t0 < 120:
        if syncing(B_BASE, sb):
            began = True
            break
        if all(exists(B_BASE, sb, row_sel(n)) for n in names) and kept_state(B_BASE, sb) == "current":
            break  # B already holds them: nothing left to cut
        if time.time() - last_press > 4:
            click(B_BASE, sb, '[data-field="files-sync-now"]')
            last_press = time.time()
        time.sleep(0.05)
    still = syncing(B_BASE, sb)
    print(f"  B syncing: began={began} still at the cut={still} (t={time.time() - t0:.1f}s) — now reloading {label_cut}")
    mark_departure(f"{label_cut} reloads mid-sync")
    meet.goto(base_cut, sid_cut)
    return began and still


def add_big(base, sid, names, label):
    """Drive A's picker; does NOT wait for A's rows, so the cut can watch B
    from the moment the bytes start existing."""
    sent = poll(lambda: ex(base, sid, ADD_BIG, [names, BIG_SIZE]) == "sent", 30)
    print(f"  {label}: picker driven for {len(names)} × {BIG_SIZE} B: {bool(sent)}")
    return sent


KB = "plan.txt"


def keep_both_state(base, sid):
    return ex(base, sid, q('[data-field="files-keep-both"]') + "return e?e.getAttribute('data-keep-both'):null;")


def copies_of(base, sid, name):
    return ex(base, sid, _files() + "if(!w)return [];const [n]=arguments;"
              "return [...w.querySelectorAll('[data-field=\"files-row\"]')].map(r=>r.getAttribute('data-file-name'))"
              ".filter(x=>x&&x.startsWith(n+'.keep-both-'));", [name]) or []


def keep_both_phase(checks, sa, sb):
    """B-136 §2, in the browsers: the rule is the person's act on ONE device,
    travels with the folder as its rule record (B-362 R3), and once B has taken
    it (a merge base holds it) an edit on both sides is a pair of files, not a
    conflict; keeping one travels back."""
    print(f"\n── 12k. A turns on keep-both; both edit {KB} ──")
    click(A_BASE, sa, '[data-field="files-keep-both-toggle"]')
    on_a = poll(lambda: keep_both_state(A_BASE, sa) == "on", 20)
    print(f"  A's folder says keep-both: {keep_both_state(A_BASE, sa)!r}")
    checks["A turns on keep-both for the folder (the person's act)"] = bool(on_a)
    on_b = sync_until(B_BASE, sb, lambda: keep_both_state(B_BASE, sb) == "on", label="the rule reached B")
    checks["the keep-both rule travels to B with the folder"] = on_b
    if not (on_a and on_b):
        return
    add_text(A_BASE, sa, KB, 800, "A")
    sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, row_sel(KB)), label=f"{KB} on B")
    edit_both(sa, sb, KB, 1500, 2500)
    time.sleep(2)
    pair = f'[data-field="files-keep-both-pair"][data-file-name="{KB}"]'
    got = sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, pair), label=f"{KB} pair on B")
    conflict = exists(B_BASE, sb, f'[data-field="files-conflict"][data-file-name="{KB}"]')
    print(f"  pair row: {text(B_BASE, sb, pair)!r:.160}  conflict row too: {conflict}  copies: {copies_of(B_BASE, sb, KB)}")
    checks["an edit on both sides is a PAIR of files on B, not a conflict"] = got and not conflict
    if not got:
        print("  ...and A's side:")
        stalled(A_BASE, sa)
        return
    click(B_BASE, sb, pair + ' [data-field="files-keep-both-compare"]')
    shown = poll(lambda: (lambda t: t if t and "◀" in t and "▶" in t else None)(
        text(B_BASE, sb, '[data-field="files-keep-both"] [data-field="files-compare-diff"]')), 60)
    checks["Compare shows the two files of the pair line by line"] = bool(shown)
    click(B_BASE, sb, pair + ' [data-field="files-keep-both-copy"]')
    one_b = poll(lambda: not exists(B_BASE, sb, pair) and not copies_of(B_BASE, sb, KB) and exists(B_BASE, sb, row_sel(KB)), 60)
    print(f"  after keeping the other version on B: one {KB}={bool(one_b)}  notice={notice(B_BASE, sb)!r}")
    checks["keeping one version leaves one file on B"] = bool(one_b)
    one_a = poll(lambda: exists(A_BASE, sa, row_sel(KB)) and not copies_of(A_BASE, sa, KB)
                 and not exists(A_BASE, sa, f'[data-field="files-keep-both-pair"][data-file-name="{KB}"]'), 150, every=3)
    print(f"  on A: {KB}={text(A_BASE, sa, row_sel(KB))!r:.60}  copies={copies_of(A_BASE, sa, KB)}")
    checks["the choice travels: A ends with one file too"] = bool(one_a)


def mid_sync_phases(checks, sa, sb, folder_id, kept_id):
    # ── 12c. A drops mid-sync ────────────────────────────────────────
    print(f"\n── 12c. A adds {BIG_COUNT} × {BIG_SIZE} B; A reloads mid-sync ─")
    add_big(A_BASE, sa, bigs(BIG1), "A")
    began = start_sync_then(sb, A_BASE, sa, "A", bigs(BIG1))
    t0 = time.time()
    ended = poll(lambda: not syncing(B_BASE, sb), 180, every=1.0)
    print(f"  B's sync ended: {bool(ended)} after {time.time() - t0:.1f}s  "
          f"state={kept_state(B_BASE, sb)!r}  status={kept_status(B_BASE, sb)!r:.140}")
    checks["A's reload landed while B was syncing (else this phase tested nothing)"] = began
    checks["B's sync ends when A drops mid-sync — no wedge"] = bool(ended)
    if not meet.wait_boot(A_BASE, sa, "A"):
        checks["A came back after its reload"] = False
        return
    open_folder(A_BASE, sa, "A", folder_id)
    t0 = time.time()
    done = sync_until(B_BASE, sb, lambda: all(exists(B_BASE, sb, row_sel(n)) for n in bigs(BIG1))
                      and kept_state(B_BASE, sb) == "current" and not syncing(B_BASE, sb),
                      budget=240, label=f"{BIG1} current on B after A came back")
    checks["with A back, B's next sync completes the cut one"] = done
    if not done:
        for side, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
            keep = ("folder-sync", "renew", "reach", "connect", "data channel")
            for l in [l for l in meet.log_lines(base, sid) if any(k in l for k in keep)][-15:]:
                print(f"    {side}: {l[:300]}")
        return

    # ── 12d. B reloads mid-sync ──────────────────────────────────────
    print(f"\n── 12d. A adds {BIG_COUNT} more; B reloads mid-sync ─")
    add_big(A_BASE, sa, bigs(BIG2), "A")
    began = start_sync_then(sb, B_BASE, sb, "B", bigs(BIG2))
    if not meet.wait_boot(B_BASE, sb, "B"):
        checks["B came back after its reload"] = False
        return
    open_folder(B_BASE, sb, "B", kept_id)
    # No press: B's background job (3 s after boot, then every 30 s) owns this.
    states = []
    def finished():
        st = kept_state(B_BASE, sb)
        if not states or states[-1] != st:
            states.append(st)
        return all(exists(B_BASE, sb, row_sel(n)) for n in bigs(BIG2)) and st == "current" and not syncing(B_BASE, sb)
    t0 = time.time()
    done = poll(finished, 180, every=1.0)
    print(f"  {BIG2} current on B with no press: {bool(done)} after {time.time() - t0:.1f}s  states seen: {states}")
    checks["B's reload landed while it was syncing (else this phase tested nothing)"] = began
    checks["after B reloads mid-sync, its background sync finishes it"] = bool(done)


def sync_phases(checks, sa, sb, pa, pb, folder_id):
    # ── 8. A gives B Can edit, after B connected ─────────────────────
    print("\n── 8. A: B can edit ───────────────────────────")
    ex(A_BASE, sa, PICK_ROLE, [pb, "edit"])
    on = poll(lambda: exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"][data-role="edit"]'), 30)
    print(f"  A's folder says B can edit: {bool(on)}  notice={notice(A_BASE, sa)!r}")
    checks["A gave B Can edit after B connected"] = bool(on)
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
    said = poll(lambda: (lambda n: n if n and "Adding" not in n else None)(notice(B_BASE, sb)), 120)
    print(f"  notice: {said!r}")
    checks["keeping it says up to date (bytes held, pull landed)"] = bool(said) and "up to date" in said
    if not checks["keeping it says up to date (bytes held, pull landed)"]:
        return report(checks, sa, sb)

    click(B_BASE, sb, '[data-chip="my-files"]')
    kept_id = poll(lambda: ex(B_BASE, sb, FOLDER_PATH, [FOLDER]), 30)
    print(f"  B's own folder id for {FOLDER!r}: {kept_id}  (A's is {folder_id})")
    # FILES A6-1/A7-1: one folder, the SAME id at every member (the copy model's
    # new id, B-114, is retired with it -- DESIGN-2026-11-27-s).
    checks["the folder is in B's My files, under A's own id (A7-1)"] = bool(kept_id) and kept_id == folder_id
    if not kept_id:
        return report(checks, sa, sb)
    click(B_BASE, sb, f'[data-field="files-folder"][data-folder-path="{kept_id}"]')
    current = poll(lambda: kept_state(B_BASE, sb) == "current" and exists(B_BASE, sb, row_sel(NAME)), 60)
    print(f"  kept-state={kept_state(B_BASE, sb)!r}  {NAME} listed={exists(B_BASE, sb, row_sel(NAME))}")
    checks["B's folder is kept and current, with A's file in it"] = bool(current)
    if hand_run.ON and current:
        hand_run.run(checks, sa, sb, pa, pb, kept_id)
    if SYNC_HIDDEN:
        return sync_hidden_phase(checks, sa, sb)
    if AWAY_CUT:
        return away_phase(checks, sa, sb, kept_id)
    if SOAK_ROUNDS:
        soak_phase(checks, sa, sb, pa, pb)
        return report(checks, sa, sb)

    # ── 10. A adds a file; B syncs ───────────────────────────────────
    print(f"\n── 10. A adds {NOTE}; B syncs ──────────────────")
    add_file(A_BASE, sa, NOTE, 1000, "A")
    poll(lambda: exists(A_BASE, sa, row_sel(NOTE)), 60)
    arrived = sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, row_sel(NOTE)), label=f"{NOTE} on B")
    checks["a file A added arrives on B"] = arrived
    if MANY:
        many_small_files(checks, sa, sb)
        if UPLOAD_ONLY:
            # The rest of the gate would run while B syncs the MANY files in the
            # background, and time out behind it (measured 2026-11-14).
            return report(checks, sa, sb)

    # ── 11. Both change it while apart ───────────────────────────────
    # ⭐ FILES DRAFT 6: a folder keeps both by default. This phase is about a
    # conflict the person settles, so A first picks *Let me choose* and the rule
    # travels to B; 12k turns keep-both back on.
    print(f"\n── 11. A picks Let me choose; both change {NOTE} ─")
    checks["a new folder keeps both by default (FILES DRAFT 6)"] = keep_both_state(A_BASE, sa) == "on"
    click(A_BASE, sa, '[data-field="files-keep-both-toggle"]')
    off_a = poll(lambda: keep_both_state(A_BASE, sa) == "off", 20)
    off_b = sync_until(B_BASE, sb, lambda: keep_both_state(B_BASE, sb) == "off", label="Let me choose reached B")
    checks["Let me choose travels to B with the folder"] = bool(off_a) and off_b
    edit_both(sa, sb, NOTE, 5000, 3000)
    time.sleep(3)
    conflict = f'[data-field="files-conflict"][data-file-name="{NOTE}"]'
    # ⛔ The conflict surfaces on WHICHEVER SIDE PULLS FIRST — that is the
    # product, not a flake (`memory/testing-and-the-gates`, the `edit_both`
    # entry). This step bet on B for months and won every recorded run; on
    # 11-29 A's doorbell pull got there first, B was correctly held behind A's
    # open conflict, and three checks went red on a rig premise (`D26`). So
    # find the side, then settle it THERE; the other side is the one waiting.
    sides = {"A": (A_BASE, sa, "4.9 KB"), "B": (B_BASE, sb, "2.9 KB")}
    t0 = time.time()
    where = None
    while time.time() - t0 < 90 and not where:
        where = next((k for k, (b, s_) in (("B", (B_BASE, sb)), ("A", (A_BASE, sa))) if exists(b, s_, conflict)), None)
        if not where:
            click(B_BASE, sb, '[data-field="files-sync-now"]')
            time.sleep(3)
    raised = bool(where)
    print(f"  conflict surfaced on: {where or 'NEITHER'} after {time.time() - t0:.1f}s")
    for side, (b_, s_) in (("A", (A_BASE, sa)), ("B", (B_BASE, sb))):
        n_ = ex(b_, s_, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
        print(f"  B-370: {side}'s conflicts right after: {n_!r}")
    X, Y = (where, "B" if where == "A" else "A") if where else ("B", "A")
    xb, xs, _ = sides[X]
    yb, ys, y_own = sides[Y]
    n_conf = ex(xb, xs, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
    print(f"  conflicts on {X}: {n_conf}  row text={text(xb, xs, conflict)!r}")
    checks["an edit on both sides surfaces as ONE conflict, on the side that pulled first"] = raised and n_conf == "1"
    if not raised:
        # No conflict is one of two very different things: the edits were
        # ordered (one side synced the other's before editing — no loss), or
        # one was silently overwritten (a release blocker). Say which.
        stalled(B_BASE, sb)
        for side, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
            print(f"  {side}'s {NOTE} row: {text(base, sid, row_sel(NOTE))!r}")
            keep = ("folder-sync: pulled", "folder-sync: following", "files: placed")
            for l in [l for l in meet.log_lines(base, sid) if any(k in l for k in keep) and "already_in_sync" not in l][-12:]:
                print(f"    {side} @edit: {l[:900]}")
    if raised:
        # ⛔ While X's conflict is OPEN, Y syncs from X. X's head is now the
        # kernel's merge version, holding X's side of the conflicted file as
        # its provisional content; a person does not pick in 3 s, and Y's
        # follow-back runs every 30 s. Y must still have Y's own edit after it.
        y_size = lambda: text(yb, ys, row_sel(NOTE)) or ""
        flipped = sync_until(yb, ys, lambda: y_own not in y_size(), budget=40,
                             label=f"{Y}'s {NOTE} replaced while {X}'s conflict is open")
        print(f"  {Y}'s {NOTE} with {X}'s conflict open: {y_size()!r:.60}")
        # ⭐ B-372 (operator, 12-12 (b)): both doorbells merge at once and both merges bind
        # one side, so Y's own merge can displace Y's edit into Y's OWN open conflict at
        # t = 0. Nothing is lost then: Y's edit is that conflict's other side. What must
        # hold is that Y is told: its row links to the conflict on that path.
        y_conf_row = exists(yb, ys, f'[data-field="files-conflict"][data-file-name="{NOTE}"]')
        y_row_link = exists(yb, ys, row_sel(NOTE) + ' [data-field="files-row-conflict"]')
        print(f"  {Y}'s own conflict on {NOTE}: {bool(y_conf_row)}  its row links to it: {bool(y_row_link)}")
        checks["while one side's conflict is open, the other keeps its own edit, or holds it in its own conflict its row links to (B-372)"] = \
            (not flipped) or (bool(y_conf_row) and bool(y_row_link))
        # B-136 §3: not by luck of hash order — Y's follow-back is HELD on X's
        # `unsettled` mark, and Y's card says what it is waiting on.
        # ⛔ A hold is a fact about Y's NEXT pull, so drive one before reading (12-13 (d)):
        # read at once, the card is Y's t=0 pull, which landed — `current` in 4 of 6 runs on
        # record (b370-25e5-run1/2, b370-3629-run1, b372-leg-run1), `waiting` in 2, and
        # the same conflicts every time. Still `current` after Y's own pull is the defect.
        sync_until(yb, ys, lambda: kept_state(yb, ys) == "waiting", budget=40,
                   label=f"{Y}'s follow-back held on {X}'s conflict")
        y_state = kept_state(yb, ys)
        y_line = text(yb, ys, '[data-field="files-kept-status"]')
        print(f"  {Y}'s kept card with {X}'s conflict open: state={y_state!r}  status={y_line!r:.120}")
        checks["the other side is told it is waiting on the conflict (B-136 §3)"] = y_state == "waiting"
        # B-136 §5: the wait has an escape on Y and a name on X. The escape is
        # only LOOKED for here (pressing it would end the hold this step
        # proves); what it does is gated natively (`Hold::TakeAnyway`).
        y_take = exists(yb, ys, '[data-field="files-take-anyway"]')
        x_holds = text(xb, xs, '[data-field="files-conflict-holds"]')
        print(f"  {Y} offers take-anyway={bool(y_take)}  {X} told who waits={x_holds!r:.100}")
        checks["the waiting side can take the other's version anyway; the other is told (B-136 §5)"] = bool(y_take) and bool(x_holds)
        # ⭐ B-136: compare, then keep BOTH — nothing is overwritten.
        click(xb, xs, conflict + ' [data-field="files-conflict-compare"]')
        diff = '[data-field="files-compare-diff"]'
        shown = poll(lambda: (lambda t: t if t and "◀" in t and "▶" in t else None)(text(xb, xs, diff)), 60)
        panel = text(xb, xs, '[data-field="files-compare"]')
        print(f"  compare: panel={panel!r:.160}")
        checks["Compare shows both versions line by line (B-136)"] = bool(shown)
        click(xb, xs, conflict + ' [data-field="files-conflict-both"]')
        gone = poll(lambda: not exists(xb, xs, conflict), 60)
        both_x = poll(lambda: exists(xb, xs, row_sel(NOTE)) and exists(xb, xs, row_sel(COPY)), 30)
        print(f"  after keeping both: conflict gone={bool(gone)}  {COPY} on {X}={bool(both_x)}  notice={notice(xb, xs)!r}")
        checks["Keep both settles the conflict and keeps both files where it was raised"] = bool(gone) and bool(both_x) \
            and "Couldn" not in (notice(xb, xs) or "")
        # The other side's follow-back runs on its own timer (30 s); two rounds of budget.
        both_y = poll(lambda: exists(yb, ys, row_sel(NOTE)) and exists(yb, ys, row_sel(COPY)), 150, every=3)
        print(f"  on {Y}: {NOTE}={text(yb, ys, row_sel(NOTE))!r:.60}  {COPY}={text(yb, ys, row_sel(COPY))!r:.60}")
        checks["both versions reach the other side (Keep both travels)"] = bool(both_y)
        # ⛔ B-370: both members' doorbells pull at once, so BOTH can record the
        # conflict. Settling it on X must leave Y holding none, or Y's share says
        # `unsettled` forever and X is held behind Y (kept-version §3f.2).
        y_conf = lambda: ex(yb, ys, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
        y_open = poll(lambda: y_conf() == "0", 60, every=3)
        print(f"  {Y}'s own conflicts once {X} settled: {y_conf()!r}")
        checks["once one side settles, the other holds no conflict of its own (B-370, §3f.2)"] = bool(y_open)

    # ── 12. A deletes the first file ─────────────────────────────────
    print(f"\n── 12. A deletes {NAME} ────────────────────────")
    click(A_BASE, sa, row_sel(NAME) + ' [data-field="files-remove"]')
    # Delete asks inline (B-131): press the form's own Delete.
    poll(lambda: click(A_BASE, sa, '[data-field="files-delete-confirm"]') == "clicked", 10)
    removed_a = poll(lambda: not exists(A_BASE, sa, row_sel(NAME)), 30)
    print(f"  gone on A: {bool(removed_a)}")
    # ⛔ An absence is only evidence where the thing could be seen: B's kept
    # card must be open, or a window on any other screen passes this
    # (11-29 (e): it did, with B parked in Shared with me).
    travelled = sync_until(B_BASE, sb, lambda: exists(B_BASE, sb, '[data-field="files-kept"]')
                           and not exists(B_BASE, sb, row_sel(NAME)), label=f"{NAME} gone on B")
    checks["a delete on A travels to B (K-31)"] = bool(removed_a) and travelled
    if not travelled:
        # B-370: B's pull answered *Held: A has a conflict open* with no conflict on
        # A's screen. Say what A's own record of its conflicts holds, and what A
        # logged when it marked its share.
        a_conf = ex(A_BASE, sa, q('[data-field="files-kept"]') + "return e?e.getAttribute('data-conflicts'):null;")
        a_rows = ex(A_BASE, sa, _files() + "if(!w)return null;"
                    "return [...w.querySelectorAll('[data-field=\"files-conflict\"]')].map(r=>r.getAttribute('data-file-name'));")
        print(f"  A's kept card: state={kept_state(A_BASE, sa)!r} conflicts={a_conf!r} conflict rows={a_rows!r}")
        needles = ("marked our share", "folder-sync: pulled", "folder-sync: kept", "resolved", "conflicts = [")
        for l in [l for l in meet.log_lines(A_BASE, sa) if any(k in l for k in needles)][-40:]:
            print(f"    A @12: {l[:700]}")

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

    keep_both_phase(checks, sa, sb)

    if MID_SYNC:
        mid_sync_phases(checks, sa, sb, folder_id, kept_id)

    # ── 13. A goes away ──────────────────────────────────────────────
    print("\n── 13. A goes away; B still has everything ────")
    mark_departure("A's session closed")
    KEEPALIVE[:] = [(B_BASE, sb)]
    meet.rq(A_BASE, "DELETE", f"/session/{sa}")
    away = sync_until(B_BASE, sb, lambda: kept_state(B_BASE, sb) == "away", budget=180, label="kept, not current")
    status_line = text(B_BASE, sb, '[data-field="files-kept-status"]')
    print(f"  status line: {status_line!r}")
    checks["with A gone, B's folder is kept-not-current (never 'up to date')"] = away
    if hand_run.ON:
        checks["with A gone, B's line reads 'Couldn't reach … since <time>' (slice 3)"] = hand_run.says_since(
            status_line, "Couldn't reach")
        hand_run.shot(B_BASE, sb, "B-with-A-gone", '[data-field="files-kept"]')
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
    if MID_SYNC:
        # The file whose sync B's reload cut (12d): with A gone, a save can only
        # be served from B's own store, so this proves the bytes landed.
        click(B_BASE, sb, row_sel(BIG2) + ' [data-field="files-save"]')
        def saved_big():
            hit = [l for l in meet.log_lines(B_BASE, sb) if "saved to this device" in l and BIG2 in l]
            return "saved" if hit else None
        big_out = poll(saved_big, 90)
        print(f"  save {BIG2} with A gone: {big_out!r}")
        checks[f"B saves {BIG2} with A gone — the sync its reload cut finished"] = big_out == "saved"
    return report(checks, None, sb)  # A's session was deleted above


MONITOR = meet._windows("System Monitor") + (
    "const w=out.length?out[out.length-1]:null;if(!w)return null;"
    "const f=k=>{const e=w.querySelector('[data-field=\"'+k+'\"]');return e?Number(e.getAttribute('data-value')):null;};"
    "return {wasm:f('monitor-wasm'),in_use:f('monitor-wasm-in-use'),peak:f('monitor-wasm-peak'),"
    "resident:f('monitor-store-resident'),on_disk:f('monitor-store-on-disk'),pending:f('monitor-store-pending')};")


def subscription_count(base, sid, pid):
    """The extension's registry at this peer (`/{pid}/system/subscription/`),
    counted off the Shell's own `ls` — one path per line."""
    before = ex(base, sid, meet.SHELL_TEXT) or ""
    meet.run_until(base, sid, f"ls /{pid}/system/subscription/", lambda: len(ex(base, sid, meet.SHELL_TEXT) or "") > len(before), tries=5)
    time.sleep(0.5)
    said = (ex(base, sid, meet.SHELL_TEXT) or "")[len(before):]
    if "(empty:" in said:
        return 0
    # Every non-blank line but the echoed command: `ls_op` prints one entry per
    # line. The first call prints what it counted, so the parse is checkable.
    # The listing prints the prefix itself first: an entry is a line with an id
    # after `system/subscription/` (measured 2026-11-28: the header was counted).
    lines = [l for l in said.splitlines() if "ls /" not in l and l.strip().split("system/subscription/", 1)[-1:] != [""]
             and "system/subscription/" in l]
    if not SUB_LS_SEEN:
        SUB_LS_SEEN.append(1)
        print("    (subscription ls, raw: " + " | ".join(l.strip()[:90] for l in lines[:4]) + (" …)" if len(lines) > 4 else ")"))
    return len(lines)


SUB_LS_SEEN = []


def soak_phase(checks, sa, sb, pa, pb):
    print(f"\n── SOAK: {SOAK_ROUNDS} rounds × {SOAK_FILES} new + 1 rewritten file, each side ──")
    for base, sid in ((A_BASE, sa), (B_BASE, sb)):
        ex(base, sid, meet.spawn_script("System Monitor"))
    poll(lambda: ex(A_BASE, sa, MONITOR) and ex(B_BASE, sb, MONITOR), 30)
    mib = lambda b: "—" if b is None else f"{b / 1048576:.1f}"
    rows, ok = [], True

    expected = set()

    def names_on(base, sid):
        return set((ex(base, sid, ROWS_WITH, ["soak-"]) or {}).keys())

    def sample(r, took, pressed):
        for lbl, base, sid, pid in (("A", A_BASE, sa, pa), ("B", B_BASE, sb, pb)):
            m = ex(base, sid, MONITOR) or {}
            subs = subscription_count(base, sid, pid)
            extras = sorted(names_on(base, sid) - expected)
            extra = len(extras)
            if extras and r == SOAK_ROUNDS:
                print(f"    {lbl} extra rows (last round): {extras[:8]}{' …' if len(extras) > 8 else ''}")
            rows.append((r, lbl, m, subs))
            print(f"  round {r:>3} {lbl}: converged {took}{' (pressed)' if pressed else ''}  wasm {mib(m.get('wasm'))}  in use "
                  f"{mib(m.get('in_use'))} (peak {mib(m.get('peak'))})  store {mib(m.get('resident'))} / disk {mib(m.get('on_disk'))}"
                  f"  pending {m.get('pending')}  subscriptions {subs}  extra rows {extra}", flush=True)

    sample(0, "-", False)
    for r in range(1, SOAK_ROUNDS + 1):
        names = {s: [f"soak-{s}-{r:03d}-{k:02d}.txt" for k in range(SOAK_FILES)] + [f"soak-{s}-edited.txt"] for s in "ab"}
        for s, base, sid in (("a", A_BASE, sa), ("b", B_BASE, sb)):
            poll(lambda: ex(base, sid, ADD_MANY, [names[s], r]) == "sent", 20)
        expected.update(names["a"] + names["b"])
        # EVERY expected name on both sides — a count by prefix passed early
        # once copies appeared (measured 2026-11-28: 0.2 s from round 12).
        both = lambda: all(expected <= names_on(base, sid) for base, sid in ((A_BASE, sa), (B_BASE, sb)))
        t0 = time.time()
        got = poll(both, 60, every=1)
        pressed = False
        if not got:
            pressed = True
            got = sync_until(A_BASE, sa, both, budget=60, label=f"round {r} A") and sync_until(B_BASE, sb, both, budget=60, label=f"round {r} B")
        took = f"{time.time() - t0:.1f}s" if got else "NOT"
        ok = ok and bool(got)
        sample(r, took, pressed)
    time.sleep(20)
    sample("settled", "-", False)
    checks[f"every soak round converged on both sides ({SOAK_ROUNDS} × {SOAK_FILES}+1 each way)"] = ok

    # The shape, not one figure: first sample vs last, per side.
    print("\n  shape (round 0 → settled):")
    for lbl in "AB":
        mine = [x for x in rows if x[1] == lbl]
        a, z = mine[0], mine[-1]
        print(f"    {lbl}: in use {mib(a[2].get('in_use'))} → {mib(z[2].get('in_use'))} MiB · store "
              f"{mib(a[2].get('resident'))} → {mib(z[2].get('resident'))} MiB · subscriptions {a[3]} → {z[3]}"
              f" (max {max(x[3] for x in mine)})")


def sync_hidden_phase(checks, sa, sb):
    print(f"\n── 10h. B's tab goes to the background; A adds {NOTE}; B must pull it while hidden ─")
    # A marker the moment B is visible again: `visibilitychange` fires before
    # the first animation frame, so a pull logged BEFORE it ran while hidden.
    ex(B_BASE, sb, "if(!window.__spike_vis){window.__spike_vis=1;document.addEventListener('visibilitychange',"
                   "()=>{if(!document.hidden)(window.__entity_browser_log_push||(e=>window.__entity_browser_log.push(e)))({level:'mark',args:['SPIKE: B visible again']});});}"
                   "return 1;")
    start = ex(B_BASE, sb, "return (window.__entity_browser_log_dropped||0)+(window.__entity_browser_log||[]).length;")
    b_app = meet.rq(B_BASE, "GET", f"/session/{sb}/window")["value"]
    b_blank = meet.rq(B_BASE, "POST", f"/session/{sb}/window/new", {"type": "tab"})["value"]["handle"]
    meet.rq(B_BASE, "POST", f"/session/{sb}/window", {"handle": b_blank})
    checks["B's app tab went to the background"] = ex(B_BASE, sb, "return document.hidden;") is False
    add_file(A_BASE, sa, NOTE, 1000, "A")
    poll(lambda: exists(A_BASE, sa, row_sel(NOTE)), 60)
    time.sleep(75)  # the doorbell, then the 30 s timer as the fallback, twice over
    meet.rq(B_BASE, "DELETE", f"/session/{sb}/window")
    meet.rq(B_BASE, "POST", f"/session/{sb}/window", {"handle": b_app})
    dropped = ex(B_BASE, sb, "return window.__entity_browser_log_dropped||0;")
    lines = meet.log_lines(B_BASE, sb)
    mark = next((i for i, l in enumerate(lines) if "SPIKE: B visible again" in l), None)
    # The ring keeps the first 2000 entries and the last 8000 (`index.html`); a
    # window whose start was dropped would read pre-hide lines as hidden ones.
    checks["the hidden window is still whole in B's log ring"] = start - dropped >= 2000 or dropped == 0
    window = lines[max(0, start - dropped):mark] if mark is not None else []
    pulls = [l for l in window if "folder-sync: pulled" in l and "already_in_sync" not in l]
    print(f"  marker found: {mark is not None}   pulls while hidden: {len(pulls)}")
    for l in pulls[:3]:
        print(f"    {l[:220]}")
    checks["the visible-again marker is in B's log (the window can be read)"] = mark is not None
    checks["B pulled A's new file while its tab was hidden (the duty clock)"] = bool(pulls)
    arrived = poll(lambda: exists(B_BASE, sb, row_sel(NOTE)), 60)
    checks[f"{NOTE} is on B"] = bool(arrived)
    return report(checks, sa, sb)


def away_phase(checks, sa, sb, kept_id):
    """B-205's census cell for a kept folder. See AWAY_CUT."""
    import subprocess
    ctr_b = os.environ.get("CTR_B", "")
    print(f"\n── 10a. B goes away ({AWAY_CUT}, {AWAY_S}s); A adds {NOTE}; nobody presses Sync now ─")
    mark_departure(f"census folder {AWAY_CUT}")
    KEEPALIVE[:] = [(A_BASE, sa)]
    if AWAY_CUT == "pause":
        if subprocess.run(["podman", "pause", ctr_b]).returncode != 0:
            print("\nCENSUS surface=folder cut=pause result=PRECONDITION-FAILED")
            return 1
    else:
        meet.rq(B_BASE, "POST", f"/session/{sb}/url", {"url": "about:blank"})
    time.sleep(5)
    add_file(A_BASE, sa, NOTE, 1000, "A")
    poll(lambda: exists(A_BASE, sa, row_sel(NOTE)), 60)
    t_end = time.time() + max(0, AWAY_S - 5)
    while time.time() < t_end:
        time.sleep(min(30, max(0, t_end - time.time())))
        ex(A_BASE, sa, "return 1;")
    needed = None
    if AWAY_CUT == "pause":
        subprocess.run(["podman", "unpause", ctr_b])
        print("  B unpaused; its Files window never closed")
    else:
        meet.goto(B_BASE, sb)
        if not meet.wait_boot(B_BASE, sb, "B (back)"):
            print("\nCENSUS surface=folder cut=away result=PRECONDITION-FAILED")
            return 1
        # Opening the folder is navigation, not a sync: the log says whether a
        # background pull came first.
        needed = "B reopened Files and the folder (a view, not a sync)"
        open_folder(B_BASE, sb, "B", kept_id)
    KEEPALIVE[:] = [(A_BASE, sa)]
    t0 = time.time()
    got = poll(lambda: exists(B_BASE, sb, row_sel(NOTE)), CONVERGE_BUDGET_S)
    secs = round(time.time() - t0, 1) if got else None
    blines = meet.log_lines(B_BASE, sb)
    pulls = [l for l in blines if "folder-sync: pulled" in l]
    statuses = [l.split("status", 1)[-1][:24] for l in blines if "peer-status write" in l]
    gated = sum("no one asked to reach this peer" in l for l in blines)
    print(f"  {NOTE} on B with no Sync now: {bool(got)} after {secs}s;  B's pulls logged: {len(pulls)}")
    print(f"  [H4 B] peer-status writes: {statuses or 'none'}")
    # The cause, not a theory (A1): what B's pulls answered, and whether the
    # B-272 gate (`reach_window::GatedEstablisher`) declined the dial.
    print(f"  B's dials declined by the reach-window gate: {gated}")
    for l in pulls[-2:]:
        m = l.find("outcome")
        print(f"    {l[m:m + 200] if m >= 0 else l[:200]}")
    checks[f"{NOTE}, written while B was away, arrives with nobody pressing Sync now"] = bool(got)
    print(f"\nCENSUS surface=folder cut={AWAY_CUT} converged={bool(got)} secs={secs} "
          f"needed_action={needed!r} pulls_logged={len(pulls)}")
    return report(checks, sa, sb)


def withdraw_phases(checks, sa, sb, pa, pb, folder_id):
    want = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{folder_id}"]'
    refused_sel = '[data-field="files-shared-refused"]'
    late_row = f'[data-field="files-shared-file"][data-file-name="{LATE}"]'
    with_b = f'[data-field="files-shared-with-row"][data-peer="{pb}"]'

    # ── W1. A adds a second file; B lists it on the token it holds ──────
    print(f"\n── W1. A adds {LATE}; B re-opens the folder ─────")
    add_file(A_BASE, sa, LATE, 3000, "A")
    poll(lambda: exists(A_BASE, sa, row_sel(LATE)), 60)

    def relisted():
        if exists(B_BASE, sb, late_row):
            return True
        click(B_BASE, sb, '[data-field="files-shared-back"]')
        if poll(lambda: exists(B_BASE, sb, want), 10, every=0.5):
            click(B_BASE, sb, want)
            poll(lambda: exists(B_BASE, sb, late_row) or exists(B_BASE, sb, refused_sel), 20)
        return exists(B_BASE, sb, late_row)
    listed = poll(relisted, 90, every=3)
    print(f"  {LATE} listed on B: {bool(listed)}")
    checks[f"B lists {LATE} on the token it holds (the control)"] = bool(listed)
    if not listed:
        return report(checks, sa, sb)

    # ── W1b. A shares a second folder with B; B finds it ─────────────────
    keep_id = None
    want_keep = None
    if WITHDRAW == "1" and KEEP:
        print(f"\n── W1b. A: a second folder {KEEP!r}, shared with B — the one NOT withdrawn ─")
        click(A_BASE, sa, '[data-chip="my-files"]')
        poll(lambda: ex(A_BASE, sa, NEW_FOLDER, [KEEP]) == "clicked", 20)
        keep_id = poll(lambda: ex(A_BASE, sa, FOLDER_PATH, [KEEP]), 30)
        print(f"  folder id: {keep_id}")
        if keep_id:
            click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{keep_id}"]')
            poll(lambda: exists(A_BASE, sa, '[data-field="files-folder-sharing"]'), 20)
            poll(lambda: ex(A_BASE, sa, PICK_TARGET, [pb]) == "picked", 30)
            time.sleep(2)  # the Share button carries the pick AS RENDERED (phase 4)
            click(A_BASE, sa, '[data-field="files-share-folder"]')
            poll(lambda: exists(A_BASE, sa, with_b), 30)
            want_keep = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{keep_id}"]'
            click(B_BASE, sb, '[data-field="files-shared-back"]')

            def both():
                if exists(B_BASE, sb, want_keep) and exists(B_BASE, sb, want):
                    return True
                if not exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
                    click(B_BASE, sb, '[data-field="files-shared-refresh"]')
                return False
            keep_listed = poll(both, 120, every=3)
        else:
            keep_listed = False
        print(f"  B lists both folders: {bool(keep_listed)}")
        checks[f"B lists the second folder {KEEP!r} too (the discriminator's control)"] = bool(keep_listed)
        if not keep_listed:
            return report(checks, sa, sb)
        # W3 saves from inside the first folder on B: open it again.
        click(B_BASE, sb, want)
        poll(lambda: exists(B_BASE, sb, late_row), 30)
        # W2 presses Stop sharing on the folder A has OPEN: put it back on the first.
        click(A_BASE, sa, '[data-chip="my-files"]')
        poll(lambda: click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{folder_id}"]') == "clicked", 30)
        poll(lambda: exists(A_BASE, sa, with_b), 30)

    # ── W2. A stops sharing with B ───────────────────────────────────
    print(f"\n── W2. A: Stop sharing with B{' — then reload at once' if WITHDRAW == 'reload' else ''} ─")
    control = WITHDRAW == "reload-control"
    # No deliberate cut here: the press revokes B's token and B renews on the open
    # connection (core `-F`), so §11.5's one-establishment bound covers the whole
    # run. Under `-E` E1 the renew was refused and B met A a second time (B-292).
    pressed = "not pressed (control)" if control else click(A_BASE, sa, with_b + ' [data-field="files-stop-sharing"]')
    print(f"  pressed: {pressed}")
    if WITHDRAW == "reload":
        # The premise is *the press is kept, the reconcile's pass is cut*. A
        # write is seen once kept (Direct on IndexedDB, Worker), so B leaving
        # A's list IS the press kept; reloading before it measures a click the
        # store never had (D26). Measured: a reload 0 ms after the click lost
        # the press and A still shared with B.
        kept = poll(lambda: exists(A_BASE, sa, '[data-field="files-folder-sharing"]')
                    and not exists(A_BASE, sa, with_b), 60)
        print(f"  the press is kept (B left A's list) before the reload: {bool(kept)}")
        checks["the press is kept before A reloads"] = bool(kept)
    if WITHDRAW in ("reload", "reload-control"):
        meet.goto(A_BASE, sa)
        booted = meet.wait_boot(A_BASE, sa, "A")
        open_files(A_BASE, sa, "A")
        click(A_BASE, sa, '[data-chip="my-files"]')
        poll(lambda: click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{folder_id}"]') == "clicked", 30)
        checks["A came back after the reload"] = bool(booted)
    elif WITHDRAW == "hidden":
        # A new tab in A's browser, focused: A's app tab is now hidden and its
        # requestAnimationFrame stops. A stays there until W3 has its answer.
        a_app = meet.rq(A_BASE, "GET", f"/session/{sa}/window")["value"]
        a_blank = meet.rq(A_BASE, "POST", f"/session/{sa}/window/new", {"type": "tab"})["value"]["handle"]
        meet.rq(A_BASE, "POST", f"/session/{sa}/window", {"handle": a_blank})
        hidden = ex(A_BASE, sa, "return document.hidden;")  # the blank tab: visible
        print(f"  A's app tab is in the background (the blank tab hidden={hidden!r})")
        checks["A's app tab went to the background"] = hidden is False
    else:
        # `share.access_ended`, drawn by `ShareAck` only once the revoke landed
        # (`WithdrawalNotice::complete`); *no new access* is the step before it.
        said = poll(lambda: (lambda n: n if n and "access ended" in n else None)(notice(A_BASE, sa)), 60)
        print(f"  A's notice: {said!r}  (last seen: {notice(A_BASE, sa)!r})")
        checks["A is told access ended (the revoke landed)"] = bool(said)
    if control:
        print("\n── W4 (control). B: Ask again — A answers, the folder is still there ─")
        click(B_BASE, sb, '[data-field="files-shared-back"]')

        def still_listed():
            if exists(B_BASE, sb, want):
                return True
            if not exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
                click(B_BASE, sb, '[data-field="files-shared-refresh"]')
            return False
        back = poll(still_listed, 180, every=3)
        print(f"  B finds the folder after A's reload: {bool(back)}  "
              f"asking={text(B_BASE, sb, '[data-field=' + chr(34) + 'files-shared-asking' + chr(34) + ']')!r}")
        checks["(control) with no withdrawal, B reaches A after A's reload and still finds the folder"] = bool(back)
        return report(checks, sa, sb)
    def a_lists_b_no_more():
        gone = poll(lambda: exists(A_BASE, sa, '[data-field="files-folder-sharing"]')
                    and not exists(A_BASE, sa, with_b), 60)
        print(f"  B gone from A's 'can see this folder': {bool(gone)}")
        checks["A's folder no longer lists B"] = bool(gone)
    if WITHDRAW != "hidden":  # A's page is not the focused one until after W3
        a_lists_b_no_more()

    # ── W3. B saves from the listing it has, on the token it holds ───────
    if WITHDRAW != "reload":
        print(f"\n── W3. B: save {LATE} on the token it holds ────")

        def refused(said):
            low = (said or "").lower()
            return (bool(said) and "saved" not in low.split(":")[0]
                    and any(k in low for k in ("403", "denied", "refused", "not shared", "not-shared", "hasn")))

        def save_once():
            click(B_BASE, sb, f'[data-field="files-shared-save"][data-file-name="{LATE}"]')
            return poll(lambda: (lambda n: n if n and LATE in n else None)(notice(B_BASE, sb)), 90)
        said = save_once()
        if WITHDRAW == "hidden":
            # Nothing on A's page can be read while it is hidden, so W2 could not
            # wait for *access ended*: B's first save races the revoke. B asks
            # again until refused, for a bound — only A's duty clock can end it
            # while A is in the background (with it unarmed, nothing does until
            # A comes back).
            deadline = time.time() + 90
            while not refused(said) and time.time() < deadline:
                time.sleep(3)
                said = save_once()
        print(f"  B's notice: {said!r}")
        checks["B's read on the token it already holds is refused (revoked, not left to its ttl)"] = refused(said)
        if WITHDRAW == "hidden":
            meet.rq(A_BASE, "DELETE", f"/session/{sa}/window")  # the blank tab
            meet.rq(A_BASE, "POST", f"/session/{sa}/window", {"handle": a_app})
            said = poll(lambda: (lambda n: n if n and "access ended" in n else None)(notice(A_BASE, sa)), 30)
            print(f"  back on A's app tab; A's notice: {said!r}  (last seen: {notice(A_BASE, sa)!r})")
            checks["(hidden) A is told access ended, on coming back"] = bool(said and "access ended" in said)
            a_lists_b_no_more()

    # ── W4. B asks again: A answers, and the folder is gone ─────────────
    if WITHDRAW == "reload":
        # A rebooted with no share naming B, so nothing on A listens for B any
        # more (measured: 52 unanswered offers from B, A silent). The meet is
        # the only thing that introduces them again; without it W4 would prove
        # *A is unreachable*, not *A refuses*.
        print("\n── W3'. A meets B again (the reload ended the meet) ─")
        meet.open_shell(A_BASE, sa, "A")
        meet.run_until(A_BASE, sa, f"meet tag {meet.TAG}", meet.shell_says(A_BASE, sa, "meeting at"), tries=10)
        remet = poll(lambda: pb in meet.met_ids(A_BASE, sa), 60)
        print(f"  A met B again: {bool(remet)}")
        checks["A meets B again after its reload"] = bool(remet)
    print("\n── W4. B: Ask again — A answers, nothing shared ─")
    click(B_BASE, sb, '[data-field="files-shared-back"]')

    def answered_without_it():
        if exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
            return None
        if want_keep and exists(B_BASE, sb, want_keep) and not exists(B_BASE, sb, want):
            return f"lists {KEEP!r} only"
        if exists(B_BASE, sb, want):
            click(B_BASE, sb, '[data-field="files-shared-refresh"]')
            return None
        if exists(B_BASE, sb, '[data-field="files-shared-away"]'):
            click(B_BASE, sb, '[data-field="files-shared-refresh"]')
            return None
        return text(B_BASE, sb, '[data-field="files-shared-nothing"]') or None
    nothing = poll(answered_without_it, 180, every=3)
    away = text(B_BASE, sb, '[data-field="files-shared-away"]')
    print(f"  B's list: nothing-line={nothing!r}  folder listed={exists(B_BASE, sb, want)}  away={away!r}")
    if not nothing:
        for f in ("files-shared-asking", "files-shared-away", "files-shared-faulted", "files-shared-refused",
                  "files-shared-no-devices", "files-shared-row", "files-shared-opening"):
            print(f"    B {f}: {text(B_BASE, sb, '[data-field=' + chr(34) + f + chr(34) + ']')!r:.200}")
        keep = ("renew", "reach", "connect", "dial", "refus", "shared-with-me", "403", "establish")
        for side, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
            for l in [l for l in meet.log_lines(base, sid) if any(k in l for k in keep)][-15:]:
                print(f"    {side}: {l[:260]}")
    checks["after a renew, A answers B and the folder is not listed"] = bool(nothing) and not exists(B_BASE, sb, want)
    if want_keep:
        checks[f"after the withdrawal, B still finds {KEEP!r} — the share that was NOT withdrawn (B-292)"] = (
            exists(B_BASE, sb, want_keep) and not exists(B_BASE, sb, want))
    return report(checks, sa, sb)


def report(checks, sa, sb):
    checks.update(hand_run.LATE)
    # SPIKE_LOG_DIR=<dir>: each side's whole page log, one JSON line each, for a
    # trace the filtered tails below cannot carry (a boot line, an arm decision).
    log_dir = os.environ.get("SPIKE_LOG_DIR", "").strip()
    if log_dir:
        os.makedirs(log_dir, exist_ok=True)
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            if sid is not None:
                with open(os.path.join(log_dir, f"{lbl}.jsonl"), "w") as fh:
                    fh.write("\n".join(meet.log_lines(base, sid)) + "\n")
        print(f"\n  page logs → {log_dir}/{{A,B}}.jsonl")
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
    # §11.5 diagnostic (B-135 §3): each side's OFFER deposits and channel
    # closes, interleaved with its syncs and conflict marks — so a deposit
    # count over the bound names what preceded each dial.
    keys = ("signaling offer: deposit", "data channel closed", "folder-sync: pulled", "folder-sync: marked")
    for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
        if sid is None:
            continue
        lines = [l for l in meet.log_lines(base, sid) if any(k in l for k in keys)]
        print(f"\n[{lbl}] dials / closes / syncs / marks ({len(lines)}):")
        for l in lines[-40:]:
            print(f"  {l[:220]}")
    # Uncaught throws since the first sync_until (`catch_errors`). Printed, not
    # checked: a dropped closure here was a console error on every departure
    # (entity-core-rust `0b3187c`), and a gate that only counts checks never saw it.
    for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
        if sid is None:
            continue
        errs = ex(base, sid, "return window.__spike_errors||null;")
        print(f"\n[{lbl}] uncaught on the page: {len(errs) if errs is not None else 'not captured'}")
        for e in (errs or [])[:5]:
            print(f"  {e[:300]}")
    print(f"\nRESULT: {'PASS ✅ a folder shared after connecting was found, opened, saved, kept, and stayed in sync' if ok else 'FAIL ❌'}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
