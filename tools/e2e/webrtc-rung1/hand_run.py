"""THE HAND RUN, SCRIPTED — `DESIGN-2026-11-29-a` §5, `B-227` slice 4.

`AUDIT-2026-11-28-j` §10: the shared-folder gate (then 17 checks, green, plus a
20-round soak) covered NONE of the first hand run's nine findings, each for a
stated reason. This module supplies the properties a script can, inside
`spike_shared_folder_over_webrtc.py`'s run, under `HAND_RUN=1`
(`make hand-run`):

  H0  someone reading the boot log      → no warn/error at boot outside a
                                          named allowlist (F9, `B-231`)
  H1  an edit arriving with no press    → the member's open window shows the
                                          owner's new file, nobody pressing
                                          *Sync now* (F8's control arm)
  H2  an unfocused window               → the same, with B's app window
                                          unfocused and still visible (F8,
                                          `B-230`) — and a check that the
                                          fault APPLIED, else it tested nothing
  H3  a counterpart that goes silent    → B's whole browser is frozen
                                          (`podman pause`: a sleeping laptop,
                                          the `K-73` shape — a dial into a
                                          silent peer). A must stay responsive,
                                          say *Couldn't reach … since*, and both
                                          must recover with no press (F1, F3)
  H5  a deep tree                       → a 3-deep folder with one level over
                                          a page, browsed on B one level at a
                                          time (F4, `B-226`)
  ◻   a concurrent writer on disk       → not here: a browser `File` is a
                                          snapshot; it needs the desktop leg
  ⛔  a person who does not know the model → not scriptable. Every surface is
                                          SCREENSHOT into `HAND_RUN_DIR` for a
                                          human pass against §4's sentences

Everything here is OBSERVED, never pressed for: a phase that presses *Sync now*
measures the button, not the product (H1/H2 exist because phase 10 does).
"""
import os
import re
import subprocess
import time
import base64

import __main__ as sf  # spike_shared_folder_over_webrtc, run as the script
import spike_meet_then_chat as meet

A_BASE, B_BASE, ex = meet.A_BASE, meet.B_BASE, meet.ex

ON = os.environ.get("HAND_RUN", "").strip() not in ("", "0")
OUT = os.environ.get("HAND_RUN_DIR", "").strip()
# Long enough that A's liveness gives B up (§5.4's ladder,
# `meet.LIVENESS_DEATH` = 130 s at the defaults) — under it, A never has to
# notice, and the phase tests only a stall the transport papers over.
PAUSE_SECS = int(os.environ.get("HAND_PAUSE_SECS", "0") or 0) or (meet.LIVENESS_DEATH + 20)
# A no-press arrival: the doorbell carries an edit in seconds (`B-152`); the
# 30 s timer is the fallback. Two timer rounds plus slack.
ARRIVE_SECS = int(os.environ.get("HAND_ARRIVE_SECS", "75") or 75)
# H5: one level over a page (100 rows, `B-226`), three deep.
# `boot`: stop after H0 — a two-minute loop for an intermittent boot line.
STOP = os.environ.get("HAND_RUN_STOP", "").strip()
DEEP_WIDE = int(os.environ.get("HAND_DEEP_WIDE", "130") or 130)

# ⛔ H0's allowlist: (substring, why it is not a defect). EMPTY until a line is
# judged — a warning nobody has read is exactly F9.
BOOT_WARN_ALLOW = [
    ("insecure origin — OPFS",
     "TRUE of this rig, which serves the app over plain http://host.containers.internal; "
     "an https deployment never prints it (judged 2026-11-29, first hand-run)"),
]
# H0's verdict, merged into the table at report time — a boot warning must not
# end the run before the sync phases it is not about (`main` stops at a red).
LATE = {}

_shot_n = [0]


def shot(base, sid, name, sel=None, within=None):
    """A screenshot of one surface, for the human pass. Absent dir ⇒ skipped,
    and said so — a run that saved nothing must not read as one that did.
    `within`: a script setting `w` to the window `sel` is in — the File
    Manager's when absent (a Sharing-window selector found nothing there, 11-30)."""
    if not OUT:
        return None
    os.makedirs(OUT, exist_ok=True)
    _shot_n[0] += 1
    path = os.path.join(OUT, f"{_shot_n[0]:02d}-{name}.png")
    try:
        if sel:  # the surface named, not whatever the window scrolled to
            find = (within + f"if(!w)return null;const e=w.querySelector('{sel}');") if within else sf.q(sel)
            ex(base, sid, find + "if(e)e.scrollIntoView({block:'center'});return !!e;")
        png = meet.rq(base, "GET", f"/session/{sid}/screenshot")["value"]
        with open(path, "wb") as f:
            f.write(base64.b64decode(png))
        print(f"  [shot] {os.path.basename(path)}")
        return path
    except Exception as e:  # a screenshot is evidence, never a gate
        print(f"  [shot] {name}: FAILED ({e})")
        return None


# ── H0. the boot log ─────────────────────────────────────────────────────
_LEVEL = re.compile(r'"level":"(warn|error)"|%c(WARN|ERROR)%c')


def boot_warnings(base, sid):
    return [l for l in meet.log_lines(base, sid) if _LEVEL.search(l)]


def h0_boot_log(checks, sa, sb):
    print("\n── H0. the boot log: no warning nobody has read ─")
    unread = []
    for lbl, base, sid in (("A", A_BASE, sa), ("B", B_BASE, sb)):
        lines = boot_warnings(base, sid)
        for l in lines:
            why = next((w for s, w in BOOT_WARN_ALLOW if s in l), None)
            # An unjudged line is the finding: printed WHOLE (the first sighting
            # of a boot-time dropped closure was cut at 400 chars, stack and all).
            print(f"  {lbl} {'allowed (' + why + ')' if why else 'UNREAD'}: {l[:400] if why else l}")
            if not why:
                unread.append((lbl, l))
        print(f"  {lbl}: {len(lines)} warn/error line(s) at boot")
    LATE["H0 no warning or error at boot that nobody has judged (F9)"] = not unread


# ── slice 3's sentences, in a browser for the first time ────────────────
def member_line(base, sid, pid):
    """(state, text) of this peer's line for member `pid` on the open kept card."""
    return ex(base, sid, sf.q(f'[data-field="files-kept-status"][data-member="{pid}"]')
              + "return e?[e.getAttribute('data-kept-state'),e.textContent]:null;") or (None, "")


_CLOCK = re.compile(r"\d{1,2}[:.]\d{2}")


def plain(line):
    """What a person reads: without the bidi isolates around every slot
    (U+2066–U+2069) and with the typographic apostrophe the copy uses (’) — the
    first run scored A's *Couldn’t reach* as never said, and *Uploaded ⁨138⁩* as
    not 138."""
    return re.sub("[\u2066-\u2069]", "", line or "").replace("\u2019", "'")


def says_since(line, lead):
    line = plain(line)
    return bool(line) and line.startswith(lead) and " since " in line and bool(_CLOCK.search(line))


def h_sentences(checks, sa, sb, pa, pb):
    print("\n── H-S. slice 3's sentences, as drawn ──────────")
    st, line = member_line(B_BASE, sb, pa)
    print(f"  B's line for A: state={st!r}  {line!r}")
    checks["B's line for A reads 'In sync since <time>' (slice 3, local_when unseen till now)"] = (
        st == "current" and says_since(line, "In sync since"))
    # ⭐ B-232 item 5: one row per person. A shared it, so A's row is the
    # shared-by row, and A's sync line is ON it — not on a second card.
    on_row = ex(B_BASE, sb, sf.q(f'[data-field="files-shared-by"][data-peer="{pa}"] [data-field="files-kept-status"]')
                + "return !!e;")
    rows = ex(B_BASE, sb, sf._files() + "if(!w)return -1;return w.querySelectorAll('[data-field=\"files-folder-sharing\"] [data-peer=\"'+arguments[0]+'\"]').length;", [pa])
    print(f"  A's sync line on A's row: {on_row!r}  rows naming A: {rows!r}")
    checks["one row per person: A's sync line is on A's shared-by row, and A has one row (B-232 item 5)"] = bool(on_row) and rows == 1
    shot(B_BASE, sb, "B-people-in-sync", '[data-field="files-folder-sharing"]')


# ── H1/H2. an edit arrives with nobody pressing ─────────────────────────
def arrives_unpressed(name, budget, look):
    t0 = time.time()
    while time.time() - t0 < budget:
        if look(name):
            return time.time() - t0
        time.sleep(1)
    return None


def h1_no_press(checks, sa, sb):
    print("\n── H1. A adds a file; B's window shows it, nobody pressing ─")
    name = "h1-unpressed.txt"
    sf.add_file(A_BASE, sa, name, 900, "A")
    took = arrives_unpressed(name, ARRIVE_SECS, lambda n: sf.exists(B_BASE, sb, sf.row_sel(n)))
    print(f"  on B, unpressed: {'%.1fs' % took if took is not None else 'NOT within %ds' % ARRIVE_SECS}")
    checks["H1 an owner's new file appears in the member's open window, no press (F8 control)"] = took is not None


# The app window answers over a BroadcastChannel, so a SECOND window can hold
# WebDriver's focus while the first is read — a switch back would refocus it.
RESPONDER = (
    "if(window.__hr)return 'already';"
    "window.__hr=new BroadcastChannel('hand-run');"
    "window.__hr.onmessage=e=>{const d=e.data;if(!d||d.reply)return;"
    + meet._windows("File Manager") +
    "const w=out.length?out[out.length-1]:null;"
    "window.__hr.postMessage({id:d.id,reply:{focus:document.hasFocus(),vis:document.visibilityState,"
    "has:!!(w&&w.querySelector(d.sel))}});};return 'armed';")

ASK = (
    "const [sel,done]=[arguments[0],arguments[arguments.length-1]];"
    "const bc=new BroadcastChannel('hand-run');const id=Math.random();"
    "const t=setTimeout(()=>{bc.close();done(null);},5000);"
    "bc.onmessage=e=>{if(e.data&&e.data.id===id&&e.data.reply){clearTimeout(t);bc.close();done(e.data.reply);}};"
    "bc.postMessage({id,sel});")


def ask(base, sid, sel):
    return meet.rq(base, "POST", f"/session/{sid}/execute/async", {"script": ASK, "args": [sel]})["value"]


def h2_unfocused(checks, sa, sb):
    print("\n── H2. the same, with B's window unfocused ─────")
    armed = ex(B_BASE, sb, RESPONDER)
    app = meet.rq(B_BASE, "GET", f"/session/{sb}/window")["value"]
    other = meet.rq(B_BASE, "POST", f"/session/{sb}/window/new", {"type": "window"})["value"]["handle"]
    meet.rq(B_BASE, "POST", f"/session/{sb}/window", {"handle": other})
    # Same origin, so the channel reaches the app window.
    meet.rq(B_BASE, "POST", f"/session/{sb}/url", {"url": meet.APP + "/hand-run-focus-thief"})
    time.sleep(2)
    probe = ask(B_BASE, sb, "body")
    print(f"  responder {armed}; app window reports {probe}")
    applied = bool(probe) and probe.get("focus") is False and probe.get("vis") == "visible"
    checks["H2 the fault applied: B's app window is visible and NOT focused (else it tested nothing)"] = applied
    shot(B_BASE, sb, "B-focus-thief-window")
    name = "h2-unfocused.txt"
    sf.add_file(A_BASE, sa, name, 950, "A")
    took = arrives_unpressed(name, ARRIVE_SECS,
                             lambda n: (ask(B_BASE, sb, sf.row_sel(n)) or {}).get("has"))
    print(f"  on B, unfocused and unpressed: {'%.1fs' % took if took is not None else 'NOT within %ds' % ARRIVE_SECS}")
    checks["H2 it appears in B's UNFOCUSED window, no press (F8, B-230)"] = applied and took is not None
    meet.rq(B_BASE, "DELETE", f"/session/{sb}/window")
    meet.rq(B_BASE, "POST", f"/session/{sb}/window", {"handle": app})


# ── H3. B goes silent, without going away ───────────────────────────────
def podman(*args):
    try:
        r = subprocess.run(["podman", *args], capture_output=True, text=True, timeout=30)
        return r.returncode == 0, (r.stderr or r.stdout).strip()
    except Exception as e:
        return False, str(e)


def h3_silent(checks, sa, sb, pa, pb):
    ctr = os.environ.get("CTR_B", "").strip()
    print(f"\n── H3. B's browser freezes for {PAUSE_SECS}s (podman pause {ctr or '?'}) ─")
    if not ctr:
        checks["H3 the rig could freeze B (CTR_B exported)"] = False
        return
    st0, line0 = member_line(A_BASE, sa, pb)
    print(f"  before: A's line for B: state={st0!r}  {line0!r}")
    sf.mark_departure("B frozen (podman pause)")
    ok, why = podman("pause", ctr)
    checks["H3 the rig froze B"] = ok
    if not ok:
        print(f"  pause failed: {why}")
        return
    sf.KEEPALIVE[:] = [(A_BASE, sa)]  # a call into a frozen WebDriver hangs
    t0 = time.time()
    name = "h3-while-silent.txt"
    try:
        sf.add_file(A_BASE, sa, name, 1100, "A")
        added = sf.poll(lambda: sf.exists(A_BASE, sa, sf.row_sel(name)), 60)
        checks["H3 A stays usable while B is silent: its own add lands"] = bool(added)
        # A notices on its own clock; nobody presses.
        said = None
        while time.time() - t0 < PAUSE_SECS - 5:
            st, line = member_line(A_BASE, sa, pb)
            if st == "away" and says_since(line, "Couldn't reach"):
                said = (time.time() - t0, line)
                break
            t = time.time()
            ex(A_BASE, sa, "return 1;")
            if time.time() - t > 10:  # the page answering at all is the F1 question
                print(f"  ⚠ A's page took {time.time() - t:.1f}s to answer one script")
            time.sleep(3)
        print(f"  A says: {said[1]!r} after {said[0]:.0f}s" if said else
              f"  A never said Couldn't reach in {PAUSE_SECS}s; last: {member_line(A_BASE, sa, pb)!r}")
        checks["H3 A says 'Couldn't reach them since <time>' on B's row while B is silent (F3, B-225)"] = bool(said)
        shot(A_BASE, sa, "A-while-B-silent", f'[data-field="files-kept-status"][data-member="{pb}"]')
        left = PAUSE_SECS - (time.time() - t0)
        if left > 0:
            time.sleep(left)
    finally:
        ok, why = podman("unpause", ctr)
        print(f"  unpaused after {time.time() - t0:.0f}s: {ok} {why}")
        sf.KEEPALIVE[:] = [(A_BASE, sa), (B_BASE, sb)]
    if not ok:
        checks["H3 the rig thawed B"] = False
        return
    # Both recover with nobody pressing: B redials (its channel is dead), pulls
    # the file A added while it slept, and A's line comes back.
    t1 = time.time()
    got = arrives_unpressed(name, 180, lambda n: sf.exists(B_BASE, sb, sf.row_sel(n)))
    print(f"  B has {name}: {'%.1fs after thaw' % got if got is not None else 'NOT within 180s'}")
    checks["H3 after the freeze, B gets A's file with no press (F1, K-73)"] = got is not None
    back = sf.poll(lambda: (lambda r: r[0] == "current" and says_since(r[1], "In sync since"))(member_line(A_BASE, sa, pb)), 120, every=3)
    print(f"  A's line for B {time.time() - t1:.0f}s after thaw: {member_line(A_BASE, sa, pb)!r}")
    checks["H3 A's line returns to 'In sync since <time>' on B's row with no press"] = bool(back)
    shot(A_BASE, sa, "A-after-B-thawed", f'[data-field="files-kept-status"][data-member="{pb}"]')
    shot(B_BASE, sb, "B-after-thaw", '[data-field="files-kept"]')


# ── H5. a deep tree, browsed one level at a time ────────────────────────
# A folder pick: each File carries `webkitRelativePath`, which only a real
# directory chooser sets — so it is defined on the very objects the input
# holds, which are what the app reads (`file_picker_handles`, `Pick::Folder`).
def add_tree_js():
    return sf._files() + (
        "if(!w)return 'no-window';const inp=w.querySelector('[data-field=\"files-add-folder-input\"]');"
        "if(!inp)return 'no-input';const [paths]=arguments;const dt=new DataTransfer();"
        "for(const p of paths){dt.items.add(new File([p+'\\n'],p.split('/').pop(),{type:'text/plain'}));}"
        "inp.files=dt.files;"
        "for(let i=0;i<inp.files.length;i++){Object.defineProperty(inp.files[i],'webkitRelativePath',{value:paths[i]});}"
        "if(inp.files[0].webkitRelativePath!==paths[0])return 'path-not-carried';"
        "inp.dispatchEvent(new Event('change'));return 'sent';")


def corpus():
    """`tree/` three deep, with one level of DEEP_WIDE files (over a page)."""
    paths = [f"tree/top-{i}.txt" for i in range(3)]
    paths += [f"tree/one/mid-{i}.txt" for i in range(3)]
    paths += [f"tree/one/two/wide-{i:03d}.txt" for i in range(DEEP_WIDE)]
    paths += [f"tree/one/two/three/leaf-{i}.txt" for i in range(2)]
    return paths


def h5_deep(checks, sa, sb, pa, pb):
    label = "Deep"
    print(f"\n── H5. A shares {label!r}: 3 deep, {DEEP_WIDE} files at one level ─")
    sf.click(A_BASE, sa, '[data-chip="my-files"]')
    sf.poll(lambda: ex(A_BASE, sa, sf.NEW_FOLDER, [label]) == "clicked", 20)
    fid = sf.poll(lambda: ex(A_BASE, sa, sf.FOLDER_PATH, [label]), 30)
    if not fid:
        checks["H5 A made the deep folder"] = False
        return
    sf.click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{fid}"]')
    sf.poll(lambda: sf.exists(A_BASE, sa, '[data-field="files-folder-sharing"]'), 20)
    paths = corpus()
    sent = sf.poll(lambda: (lambda r: r if r in ("sent", "path-not-carried") else None)(ex(A_BASE, sa, add_tree_js(), [paths])), 20)
    print(f"  folder pick of {len(paths)} files: {sent}")
    checks["H5 the folder pick carried relative paths (else the tree is flat and this tests nothing)"] = sent == "sent"
    if sent != "sent":
        return
    up = sf.poll(lambda: "Uploaded" in plain(sf.notice(A_BASE, sa)), 300, every=3)
    said = plain(sf.notice(A_BASE, sa))
    print(f"  A's upload settled: {bool(up)}  notice={said!r}")
    checks["H5 A's folder pick uploaded every file"] = bool(up) and f"Uploaded {len(paths)} files" in said
    for _ in range(30):
        if ex(A_BASE, sa, sf.PICK_TARGET, [pb]) == "picked":
            break
        time.sleep(1)
    time.sleep(2)
    sf.click(A_BASE, sa, '[data-field="files-share-folder"]')
    shared = sf.poll(lambda: sf.exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"]'), 30)
    checks["H5 A shared the deep folder with B (Can view, the default)"] = bool(shared)
    shot(A_BASE, sa, "A-deep-folder-shared", '[data-field="files-folder-sharing"]')
    if not shared:
        return

    sf.click(B_BASE, sb, '[data-chip="shared-with-me"]')
    want = f'[data-field="files-shared-folder"][data-shared-folder="{pa}|{fid}"]'

    def listed():
        if sf.exists(B_BASE, sb, want):
            return True
        if sf.exists(B_BASE, sb, '[data-field="files-shared-back"]'):
            sf.click(B_BASE, sb, '[data-field="files-shared-back"]')
        elif not sf.exists(B_BASE, sb, '[data-field="files-shared-asking"]'):
            sf.click(B_BASE, sb, '[data-field="files-shared-refresh"]')
        return False
    if not sf.poll(listed, 120, every=3):
        checks["H5 B finds the deep folder"] = False
        return
    sf.click(B_BASE, sb, want)
    t0 = time.time()
    seen = []
    for d in ("tree", "one", "two"):
        sel = f'[data-field="files-shared-dir"][data-folder-path$="{d}"]'
        if not sf.poll(lambda: sf.exists(B_BASE, sb, sel), 60):
            break
        sf.click(B_BASE, sb, sel)
        seen.append(d)
        time.sleep(1)
    print(f"  B walked down: {'/'.join(seen)} in {time.time() - t0:.1f}s")
    checks["H5 B opens the shared tree one level at a time, three deep"] = seen == ["tree", "one", "two"]
    rows = lambda: ex(B_BASE, sb, sf._files() + "if(!w)return [];"
                      "return [...w.querySelectorAll('[data-field=\"files-shared-file\"]')].map(r=>r.getAttribute('data-file-name'));") or []
    page1 = sf.poll(lambda: rows() or None, 60) or []
    pager = sf.text(B_BASE, sb, '[data-field="files-shared-page"]')
    has_dir = sf.exists(B_BASE, sb, '[data-field="files-shared-dir"][data-folder-path$="three"]')
    shot(B_BASE, sb, "B-deep-level-page-1", '[data-field="files-shared-pager"]')
    sf.click(B_BASE, sb, '[data-field="files-shared-next"]')
    page2 = sf.poll(lambda: (lambda r: r if r and r != page1 else None)(rows()), 60) or []
    shot(B_BASE, sb, "B-deep-level-page-2", '[data-field="files-shared-pager"]')
    names = {n.rsplit("/", 1)[-1] for n in page1 + page2}  # a row is named by its path
    wide = {f"wide-{i:03d}.txt" for i in range(DEEP_WIDE)}
    print(f"  page 1: {len(page1)} rows, pager {pager!r}, subfolder first: {has_dir}; page 2: {len(page2)} rows")
    checks[f"H5 the {DEEP_WIDE}-file level pages, every file once across the pages (B-226)"] = (
        bool(pager) and names == wide and len(page1) + len(page2) == DEEP_WIDE)
    checks["H5 the level's subfolder is on its first page (folders first)"] = has_dir


# ── H6. what a share covers (11-30) ─────────────────────────────────────
# The operator's first run: *Upload folder* at the top of the Files Hub made
# *Pictures* one more directory of the hub, and its sharing panel shared the
# whole hub without saying so.
def hub_top(base, sid):
    sf.click(base, sid, '[data-chip="my-files"]')
    for _ in range(6):
        if ex(base, sid, sf.q('[data-field="files-up"]') + "return e&&!e.disabled;"):
            sf.click(base, sid, '[data-field="files-up"]')
            time.sleep(0.5)
        else:
            return True
    return False


def h6_scope(checks, sa, sb, pa, pb):
    print("\n── H6. a folder picked at the top of the Files Hub is its own; the whole hub is asked ─")
    hub_top(A_BASE, sa)
    paths = ["Pictures/p1.txt", "Pictures/p2.txt"]
    sent = sf.poll(lambda: (lambda r: r if r in ("sent", "path-not-carried") else None)(ex(A_BASE, sa, add_tree_js(), [paths])), 20)
    up = sf.poll(lambda: "Uploaded" in plain(sf.notice(A_BASE, sa)), 60)
    pic = sf.poll(lambda: ex(A_BASE, sa, sf.FOLDER_PATH, ["Pictures"]), 30)
    print(f"  pick: {sent}  uploaded: {bool(up)}  Pictures at {pic!r}")
    checks["H6 a folder picked at the hub's top is a folder of its own (its path is an id, not 'Pictures')"] = (
        sent == "sent" and bool(pic) and pic != "Pictures" and "/" not in pic)
    if pic:
        sf.click(A_BASE, sa, f'[data-field="files-folder"][data-folder-path="{pic}"]')
        sf.poll(lambda: sf.exists(A_BASE, sa, '[data-field="files-folder-sharing"]'), 20)
        root = ex(A_BASE, sa, sf.q('[data-field="files-folder-sharing"]') + "return e?e.getAttribute('data-root'):null;")
        title = plain(sf.text(A_BASE, sa, '[data-field="files-folder-sharing"]'))
        checks["H6 its sharing panel is Pictures' own and says so"] = root == "false" and title.startswith("Pictures")
        shot(A_BASE, sa, "A-pictures-own-folder", '[data-field="files-folder-sharing"]')

    # A loose file at the top makes the hub's own folder, if it had none.
    hub_top(A_BASE, sa)
    sf.add_text(A_BASE, sa, "loose.txt", 12, "A")
    sf.poll(lambda: sf.exists(A_BASE, sa, '[data-field="files-folder-sharing"][data-root="true"]'), 30)
    for _ in range(30):
        if ex(A_BASE, sa, sf.PICK_TARGET, [pb]) == "picked":
            break
        time.sleep(1)
    sf.click(A_BASE, sa, '[data-field="files-share-folder"]')
    asked = sf.poll(lambda: sf.exists(A_BASE, sa, '[data-field="files-share-hub-confirm"]'), 10)
    said = plain(sf.text(A_BASE, sa, '[data-field="files-share-hub-confirm"]'))
    sent_early = sf.exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"]')
    print(f"  asked: {bool(asked)}  {said!r}  shared before the yes: {sent_early}")
    checks["H6 sharing the whole hub is asked first, and nothing is shared before the yes"] = bool(asked) and not sent_early
    shot(A_BASE, sa, "A-whole-hub-asked", '[data-field="files-folder-sharing"]')
    sf.click(A_BASE, sa, '[data-field="files-share-hub-cancel"]')
    gone = sf.poll(lambda: not sf.exists(A_BASE, sa, '[data-field="files-share-hub-confirm"]'), 10)
    time.sleep(2)
    after = sf.exists(A_BASE, sa, f'[data-field="files-shared-with-row"][data-peer="{pb}"]')
    checks["H6 Cancel shares nothing"] = bool(gone) and not after


# ── H7. a person named from their row; the Sharing window's rows ───────
_SHARING = meet._windows("Sharing") + "const w=out.length?out[out.length-1]:null;"


def h7_names_and_sharing(checks, sa, sb, pa, pb, home):
    """`B-232` items 6 and 7, run while both pages show the kept folder."""
    print("\n── H7. naming a person, and the Sharing window ──")
    row = f'[data-field="files-shared-by"][data-peer="{pa}"]'
    asked = sf.click(B_BASE, sb, row + ' [data-field="files-name-person"]')
    inp = f'[data-field="files-name-peer-{pa}"]'
    opened = sf.poll(lambda: sf.exists(B_BASE, sb, inp), 15)
    typed = ex(B_BASE, sb, sf._files() + "if(!w)return 'no-window';const i=w.querySelector(arguments[0]);if(!i)return 'no-input';"
               "i.value='Ana';i.dispatchEvent(new Event('input'));"
               "const s=w.querySelector('[data-field=\"files-name-peer-save\"]');if(!s)return 'no-save';s.click();return 'saved';", [inp])
    name_of = lambda: plain(ex(B_BASE, sb, sf.q(row) + "return e?e.firstElementChild.textContent:null;"))
    named = sf.poll(lambda: name_of() == "Ana", 20)
    still_asks = sf.exists(B_BASE, sb, row + ' [data-field="files-name-person"]')
    print(f"  B: asked={asked!r} form={bool(opened)} {typed!r}; A's row reads {name_of()!r}; still asks={still_asks}")
    checks["H7 B names A from A's row: it reads 'Ana' and stops asking (B-232 item 7)"] = bool(opened) and bool(named) and not still_asks
    shot(B_BASE, sb, "B-named-A", '[data-field="files-folder-sharing"]')

    ex(A_BASE, sa, meet.spawn_script("Sharing"))
    in_row = lambda field, attr: ex(A_BASE, sa, _SHARING + (
        "if(!w)return null;const b=w.querySelector('[data-field=\"sharing-open-folder\"][data-folder-id=\"'+arguments[0]+'\"]');"
        "if(!b)return null;const e=b.closest('tr').querySelector('[data-field=\"'+arguments[1]+'\"]['+arguments[2]+'=\"'+arguments[3]+'\"]');"
        "return e?e.textContent:null;"), [home, field, attr, pb])
    person = sf.poll(lambda: in_row("sharing-person", "data-peer"), 20)
    sync = plain(in_row("sharing-person-sync", "data-member"))
    print(f"  A's Sharing window, the folder's row: person={plain(person)!r} sync={sync!r}")
    checks["H7 A's Sharing window lists B on the folder's row with their role and the File Manager's sync line (item 6)"] = (
        bool(person) and "Can edit" in plain(person) and sync.startswith(("In sync", "Couldn't reach", "Not synced")))
    shot(A_BASE, sa, "A-sharing-window", '[data-field="sharing-table"]', within=_SHARING)
    clicked = ex(A_BASE, sa, _SHARING + "if(!w)return false;const b=w.querySelector('[data-field=\"sharing-open-folder\"][data-folder-id=\"'+arguments[0]+'\"]');if(b)b.click();return !!b;", [home])
    there = sf.poll(lambda: sf.exists(A_BASE, sa, f'[data-field="files-folder-sharing"][data-folder-id="{home}"]'), 20)
    checks["H7 the Sharing window's folder title opens that folder in the File Manager (item 6)"] = bool(clicked) and bool(there)


def back_home(sa, sb, home):
    """Each side's kept folder open again — where the gate's own phases look."""
    for base, sid in ((A_BASE, sa), (B_BASE, sb)):
        sf.click(base, sid, '[data-chip="my-files"]')
        sf.poll(lambda: sf.exists(base, sid, f'[data-field="files-folder"][data-folder-path="{home}"]'), 30)
        sf.click(base, sid, f'[data-field="files-folder"][data-folder-path="{home}"]')
        sf.poll(lambda: sf.exists(base, sid, '[data-field="files-kept"]'), 30)


def run(checks, sa, sb, pa, pb, home):
    """The hand-run phases, after B has added A's folder (phase 9)."""
    h_sentences(checks, sa, sb, pa, pb)
    h7_names_and_sharing(checks, sa, sb, pa, pb, home)
    shot(A_BASE, sa, "A-folder-with-B-editing", '[data-field="files-folder-sharing"]')
    h1_no_press(checks, sa, sb)
    h2_unfocused(checks, sa, sb)
    h3_silent(checks, sa, sb, pa, pb)
    h5_deep(checks, sa, sb, pa, pb)
    h6_scope(checks, sa, sb, pa, pb)
    back_home(sa, sb, home)
