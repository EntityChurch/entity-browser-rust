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

Preconditions and runner: `rung1_repro.sh`, via `make e2e-webrtc-shared-folder`.
"""
import os, sys, time

import spike_meet_then_chat as meet
import spike_file_over_webrtc as filespike  # download prefs, click helper

A_BASE, B_BASE = meet.A_BASE, meet.B_BASE
ex = meet.ex

FOLDER = os.environ.get("SHARED_FOLDER_LABEL", "Holiday").strip()
NAME = os.environ.get("SHARED_FILE_NAME", "photo.bin").strip()
SIZE = int(os.environ.get("SHARED_FILE_SIZE", "300000") or 300000)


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


NEW_FOLDER = _files() + (
    "if(!w)return 'no-window';const b=w.querySelector('[data-field=\"files-new-folder\"]');"
    "if(!b)return 'no-btn';const [label]=arguments;window.prompt=()=>label;b.click();return 'clicked';")

FOLDER_PATH = _files() + (
    "if(!w)return null;const [label]=arguments;"
    "for(const b of w.querySelectorAll('[data-field=\"files-folder\"]')){"
    "if(b.textContent.includes(label))return b.getAttribute('data-folder-path');}return null;")

# The picker's own input, assigned and `change`d — the point a real choice
# enters the app (the button opens a native dialog no harness can answer).
ADD_FILE = _files() + (
    "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-input\"]');"
    "if(!inp)return 'no-input';const [name,n]=arguments;const a=new Uint8Array(n);"
    "for(let i=0;i<n;i++)a[i]=(i*31)%251;"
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
        return report(checks, sa, sb)
    finally:
        meet.rq(A_BASE, "DELETE", f"/session/{sa}")
        meet.rq(B_BASE, "DELETE", f"/session/{sb}")


def report(checks, sa, sb):
    print("\n── shared-folder-over-webrtc gate ────────────")
    for k, v in checks.items():
        print(f"   {'✅' if v else '❌'}  {k}")
    ok = bool(checks) and all(checks.values())
    if not ok:
        for base, sid, lbl in ((A_BASE, sa, "A"), (B_BASE, sb, "B")):
            tail = [l for l in meet.log_lines(base, sid) if "renew" in l or "shared-with-me" in l][-10:]
            print(f"\n[{lbl}] renew/shared log lines:\n  " + "\n  ".join(l[:300] for l in tail))
    print(f"\nRESULT: {'PASS ✅ a folder shared after connecting was found, opened and saved' if ok else 'FAIL ❌'}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
