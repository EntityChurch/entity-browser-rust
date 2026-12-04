"""**FILES increment 1, page ↔ workbench: a browser joins a folder an
`entity-workbench-go` peer holds, and an edit at each end reaches the other.**

Arch `-28-c` A-28c-2 / `-28-h` A-28h-3: *"the one cell of the operator's goal that
has never run."* The native leg (`make crossimpl-wb-folder-dial-in`) runs the
same shape with our backend peer standing in for the page. This is the page.

Topology (`rig.sh` with `XI_MODE=folder`): THEIR `entity-shell` listening on
ws:// with **real grants** (no `-open-access`), its REPL fed from a command file
this spike appends to; our `dist/` in one Selenium Firefox, which dials them.
The browser only dials; they never dial it.

Phases, each a row in the checks table:

  1. W makes a folder (versions on) with one file.
  2. The page dials W; the handshake names W's own id.
  3. W shares the folder with the page, by the page's short alias (their
     `d4da489`: a peer that only dialed in is nameable).
  4. ⭐ The page's person finds it in Files → *Shared with me*. **The discovery
     step**: our list reads share records under OUR app's path at the holder,
     and W's `folder share` writes none (`workbench/files-share` under
     `app/workbench/`). SHARE §70 makes the path each app's, and FILES names no
     rule for how a member learns of a share. Expected RED until that is ruled.
  5. Keep on this peer: records and bytes from W.
  6. W writes a second file; it reaches the page.
  7. W follows the page's copy; a file the page adds reaches W.

Later phases run only if the earlier ones pass, and say so.
"""
import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "webrtc-rung1"))
os.environ.setdefault("RTC_A_BASE", os.environ.get("XI_GRID", "http://localhost:4458"))
os.environ.setdefault("RTC_APP", os.environ.get("XI_APP", "http://host.containers.internal:8095"))

import subprocess                                   # noqa: E402
import spike_meet_then_chat as meet                 # noqa: E402
import spike_shared_folder_over_webrtc as sf        # noqa: E402

BASE = meet.A_BASE
GO_WS = os.environ.get("XI_GO_WS", "ws://host.containers.internal:9311/ws")
GO_PID = os.environ.get("XI_GO_PID", "")
WB_REF = os.environ.get("XI_WB_REF", "unknown")
CMDS = os.environ.get("XI_WB_CMDS", "")
CTR = os.environ.get("XI_WB_CTR", "")
PROMPT = "entity:/ >"
LABEL = "Trip"


# ── their REPL ─────────────────────────────────────────────────────────────
def wb_log():
    # ONE stream: podman replays stdout and stderr separately, and two strings
    # concatenated make every offset into them wrong.
    out = subprocess.run(["podman", "logs", CTR], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return out.stdout


def wsay(cmd, budget=30):
    """One line to their REPL; its output up to the next prompt."""
    before = wb_log()
    mark, prompts = len(before), before.count(PROMPT)
    with open(CMDS, "a") as f:
        f.write(cmd + "\n")
    t0 = time.time()
    while time.time() - t0 < budget:
        log = wb_log()
        if log.count(PROMPT) > prompts:
            said = log[mark:]
            print(f"  [w] {cmd}\n" + "\n".join(f"      {l}" for l in said.strip().splitlines()))
            return said
        time.sleep(0.3)
    print(f"  [w] {cmd}: no prompt within {budget}s")
    return wb_log()[mark:]


def after(text, key):
    for line in text.splitlines():
        line = line.strip()
        if line.startswith(key):
            return line[len(key):].strip().split()[0]
    return None


def report(checks):
    print("\n── cross-impl page ↔ workbench folder gate ──")
    for k, v in checks.items():
        print(f"   {'✅' if v else '❌'}  {k}")
    ok = bool(checks) and all(checks.values())
    print(f"\nRESULT: {'PASS ✅' if ok else 'FAIL ❌'}")
    return 0 if ok else 1


def main():
    if not (GO_PID and CMDS and CTR):
        print("!! XI_GO_PID / XI_WB_CMDS / XI_WB_CTR unset: run through `rig.sh` with XI_MODE=folder")
        return 1
    print(f"page   : this app @ {os.environ.get('XI_PAIR', 'unknown')}")
    print(f"holder : entity-workbench-go @ {WB_REF} over entity-core-go @ "
          f"{os.environ.get('XI_CORE_GO_REF_USED', 'unknown')}"
          f"{'' if os.environ.get('XI_PINNED') == 'yes' else '  (UNPINNED)'}")
    print(f"         {GO_PID}   real grants, no -open-access")
    checks = {}
    if PROMPT not in wb_log():
        sf.poll(lambda: PROMPT in wb_log(), 30)

    # ── 1. W makes the folder ────────────────────────────────────────────
    print("\n── 1. W: folder new, versions on, one file ──")
    fid = after(wsay(f"folder new {LABEL}"), "id:")
    checks["W made a folder"] = bool(fid)
    if not fid:
        return report(checks)
    checks["W's versions are on"] = "versions are on" in wsay(f"folder versions {fid} on")
    wsay(f"folder write {fid} start.md written-at-W")

    sid = meet.new_session(BASE)
    sf.KEEPALIVE[:] = [(BASE, sid)]
    try:
        if not meet.wait_boot(BASE, sid, "P"):
            checks["the page booted"] = False
            return report(checks)
        meet.open_shell(BASE, sid, "P")
        own = meet.bound_peer_id(BASE, sid, "P")
        print(f"  page's own peer: {own}")
        checks["the page is not W"] = bool(own) and own != GO_PID

        # ── 2. the page dials W ──────────────────────────────────────────
        print(f"\n── 2. page: connect {GO_WS} ──")
        ok, _ = meet.run_until(BASE, sid, f"connect {GO_WS}",
                               meet.shell_says(BASE, sid, "connected to"), tries=12, gap=2.0)
        sb = meet.ex(BASE, sid, meet.SHELL_TEXT) or ""
        checks["the handshake named W's own id"] = bool(ok) and meet.short_pid(GO_PID) in sb
        if not checks["the handshake named W's own id"]:
            return report(checks)

        # ── 3. W shares it with the page, by short alias ─────────────────
        short = own[:8].lower()
        print(f"\n── 3. W: folder share {fid} {short} ──")
        said = wsay(f"folder share {fid} {short}")
        checks["W can name the page that dialed in (BW-28d-2)"] = "may now read" in said

        # ── 4. ⭐ the page's person finds it ─────────────────────────────
        print("\n── 4. page: Files → Shared with me ──")
        sf.open_files(BASE, sid, "P")
        want = f'[data-field="files-shared-folder"][data-shared-folder="{GO_PID}|{fid}"]'

        def found():
            if sf.exists(BASE, sid, want):
                return True
            if not sf.exists(BASE, sid, '[data-field="files-shared"]'):
                sf.click(BASE, sid, '[data-chip="shared-with-me"]')
            elif not sf.exists(BASE, sid, '[data-field="files-shared-asking"]'):
                sf.click(BASE, sid, '[data-field="files-shared-refresh"]')
            return False
        got = sf.poll(found, 90, every=3)
        for f in ("files-shared-nothing", "files-shared-away", "files-shared-faulted"):
            sel = '[data-field="' + f + '"]'
            t = sf.text(BASE, sid, sel)
            if t:
                print(f"    {f}: {t!r}")
        checks["⭐ the page finds the folder W shared with it (discovery)"] = bool(got)
        if not got:
            print("  ⇒ discovery is the gap: our list reads app/entity-browser/shares/ at the holder,")
            print("    and W's folder share writes no app/share/record. Phases 5-7 not run.")
            return report(checks)

        # ── 5. keep it ───────────────────────────────────────────────────
        print("\n── 5. page: open it, Keep on this peer ──")
        sf.click(BASE, sid, want)
        offered = sf.poll(lambda: sf.exists(BASE, sid, '[data-field="files-shared-keep"]'), 60)
        checks["Keep on this peer is offered (W shared versions)"] = bool(offered)
        if not offered:
            return report(checks)
        sf.click(BASE, sid, '[data-field="files-shared-keep"]')
        said = sf.poll(lambda: (lambda n: n if n and "Keeping" not in n else None)(sf.notice(BASE, sid)), 120)
        print(f"  notice: {said!r}")
        checks["keeping it says up to date"] = bool(said) and "up to date" in said
        sf.click(BASE, sid, '[data-chip="my-files"]')
        kept = sf.poll(lambda: meet.ex(BASE, sid, sf.FOLDER_PATH, [LABEL]), 30)
        checks["the page keeps it under W's own id (A7-1)"] = kept == fid
        if kept != fid:
            return report(checks)
        sf.click(BASE, sid, f'[data-field="files-folder"][data-folder-path="{fid}"]')
        checks["W's file is on the page"] = bool(sf.poll(lambda: sf.exists(BASE, sid, sf.row_sel("start.md")), 60))

        # ── 6. W → page ──────────────────────────────────────────────────
        print("\n── 6. W writes from-w.md; it reaches the page ──")
        t0 = time.time()
        wsay(f"folder write {fid} from-w.md written-at-W-later")
        arrived = sf.poll(lambda: sf.exists(BASE, sid, sf.row_sel("from-w.md")), 90)
        print(f"  arrived unasked: {bool(arrived)} at {time.time() - t0:.1f}s")
        checks["(i) an edit at W reaches the page, unasked"] = bool(arrived)

        # ── 7. page → W ──────────────────────────────────────────────────
        print("\n── 7. W follows the page; the page adds from-page.md ──")
        follow = wsay(f"folder follow {fid} {short}")
        checks["W can follow the page's copy"] = "following " in follow
        sf.add_file(BASE, sid, "from-page.md", 1200, "P")
        t0 = time.time()
        back = sf.poll(lambda: "from-page.md" in wsay(f"folder show {fid}", budget=10), 90, every=3)
        print(f"  at W: {bool(back)} at {time.time() - t0:.1f}s")
        checks["(ii) an edit at the page reaches W"] = bool(back)
        wsay("folder follows")
        return report(checks)
    finally:
        meet.rq(BASE, "DELETE", f"/session/{sid}")


if __name__ == "__main__":
    sys.exit(main())
