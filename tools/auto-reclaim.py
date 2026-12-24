#!/usr/bin/env python3
"""Remove what no build of ours will use again; keep every cache one will (meta BND-5, BR-20a-1, `B-379`).

The operator, 2026-12-20: *"clean up after itself if you're not gonna use it … We still want to use caches, but if
you don't have anything that you're gonna use, then clean up."* So nothing here caps a cache that is in use: a dir is
removed because no build has used it for a while, never because it is big. `make image` runs this first, and every
container build verb (`test`, `lint`, `wasm`, `tauri-run`, … and every `CORE_RUST_REF=` form) comes through it.

What goes, and when (the bounds meta transcribes into `disk-owners.conf`):

  1. superseded generations in every `deps/`: a copy whose stem has one written 6 h later
     (`tools/prune-superseded.py`). Never read again.
  2. pinned and live build dirs (`target[-publish]-pin-*`, `target[-publish]-live`, `src-tauri/`'s with them): idle
     PIN_IDLE_H (24 h), or beyond the PIN_KEEP (2) most recently used. Never the dir this build uses.
  3. incremental state: a crate's dir untouched INCR_DAYS (3 d), a variant nothing builds now. Hot ones stay.
     And a `target/lint-canaries/copy-*` a killed lint run left (1 d).
  4. another worktree's build dirs: idle WT_IDLE_DAYS (3 d). The worktree and its branch stay.
  5. our scratch, `~/.cache/scratch/browser-rust-*`: idle SCRATCH_DAYS (2 d). A session removes its own at close;
     this catches the one that did not. ⛔ Never a git repo holding a commit its remotes lack (a clone with held
     work): reported, kept.
  6. kernel source exports, `~/.cache/entity-browser-core-pin/<sha>` (13 MB each, `tools/core-pin.sh`): idle
     PIN_IDLE_H, never the committed pin's, never one a running container has mounted, never `mirror.git`.

*Idle* is the newest `.cargo-lock` cargo touched in the dir (every build touches it), else the dir's own mtime.

    tools/auto-reclaim.py [--act] [--current DIR] [ROOT]     a dry run without --act
    tools/auto-reclaim.py --self-test                        every rule, on a fake tree (in `make lint`)
"""
import argparse
import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
prune = __import__("prune-superseded")

HOUR = 3600.0
DAY = 24 * HOUR
PIN_IDLE_H = float(os.environ.get("PIN_IDLE_H", 24))
PIN_KEEP = int(os.environ.get("PIN_KEEP", 2))
INCR_DAYS = float(os.environ.get("INCR_DAYS", 3))
WT_IDLE_DAYS = float(os.environ.get("WT_IDLE_DAYS", 3))
SCRATCH_DAYS = float(os.environ.get("SCRATCH_DAYS", 2))
SUPERSEDED_H = float(os.environ.get("SUPERSEDED_WINDOW_H", 6))
SCRATCH_PREFIX = "browser-rust-"
PINNED = re.compile(r"target(-publish)?(-pin-.+|-live)")  # `CARGO_TARGET` = TARGET_DIR + CORE_PIN_SUFFIX
EXPORT = re.compile(r"[0-9a-f]{40}(\+p[0-9a-f]+)?")


def last_used(d):
    locks = glob.glob(os.path.join(d, "*", ".cargo-lock")) + glob.glob(os.path.join(d, "*", "*", ".cargo-lock"))
    times = [os.path.getmtime(p) for p in locks]
    return max(times) if times else os.path.getmtime(d)


def size(path):
    if os.path.isfile(path):
        return os.lstat(path).st_blocks * 512
    total = 0
    for dirpath, _, files in os.walk(path):
        for f in files:
            try:
                total += os.lstat(os.path.join(dirpath, f)).st_blocks * 512
            except OSError:
                pass
    return total


def writable_then_retry(func, path, _):
    """A test leaves read-only dirs (`b381-e2e` did); make the parent writable and try once more, else leave it."""
    try:
        os.chmod(os.path.dirname(path), 0o755)
        os.chmod(path, 0o755) if os.path.isdir(path) else None
        func(path)
    except OSError:
        pass


def holds_unpushed(p):
    """A git repo with a commit on a branch that no remote-tracking ref has. Unreadable counts as holding."""
    if not os.path.exists(os.path.join(p, ".git")):
        return False
    try:
        out = subprocess.run(["git", "-C", p, "log", "--branches", "--not", "--remotes", "--oneline", "-1"], capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return True
    return bool(out.strip())


def subdirs(d):
    return [os.path.join(d, e) for e in os.listdir(d) if os.path.isdir(os.path.join(d, e))] if os.path.isdir(d) else []


class Reclaim:
    def __init__(self, act, say=print):
        self.act, self.say, self.freed, self.removed = act, say, 0, []

    def remove(self, path, why=None):
        n = size(path)
        self.freed += n
        self.removed.append(path)
        if why:
            self.say(f"auto-reclaim: {'remove' if self.act else 'would remove'} {path} ({n / 1e9:.1f} GB, {why})")
        if self.act:
            if os.path.isdir(path):
                shutil.rmtree(path, onerror=writable_then_retry)
            else:
                os.remove(path)
        return n

    def remove_all(self, paths, what):
        if paths:
            n = sum(self.remove(p) for p in paths)
            self.say(f"auto-reclaim: {'removed' if self.act else 'would remove'} {len(paths)} {what} ({n / 1e9:.1f} GB)")


def build_dirs(root):
    tauri = os.path.join(root, "src-tauri")
    return [d for d in subdirs(root) + subdirs(tauri) if os.path.basename(d).startswith("target")]


def reclaim(r, root, current, now, scratch, exports, mounted, worktrees):
    # 1. superseded generations
    for deps in prune.deps_dirs(root):
        _, drop = prune.superseded(deps, SUPERSEDED_H * HOUR)
        r.remove_all([p for p, _, _ in drop], f"superseded file(s) in {deps}")

    # 2. pinned and live build dirs, one tag at a time
    tags = {}
    for d in build_dirs(root):
        tag = os.path.basename(d)
        if PINNED.fullmatch(tag) and tag != current:
            tags.setdefault(tag, []).append(d)
    ranked = sorted(tags.items(), key=lambda kv: max(last_used(d) for d in kv[1]), reverse=True)
    for i, (_, dirs) in enumerate(ranked):
        idle = now - max(last_used(d) for d in dirs)
        if idle > PIN_IDLE_H * HOUR or i >= PIN_KEEP:
            why = f"idle {idle / HOUR:.0f} h" if idle > PIN_IDLE_H * HOUR else f"beyond the {PIN_KEEP} most recent"
            for d in dirs:
                r.remove(d, why)

    # 3. a lint-canary copy left behind, then cold incremental crate dirs in every build dir still standing
    for d in glob.glob(os.path.join(root, "target", "lint-canaries", "copy-*")):
        if os.path.isdir(d) and now - os.path.getmtime(d) > DAY:
            r.remove(d, "a lint-canary copy left behind")
    for base in build_dirs(root):
        if base in r.removed:
            continue
        for profile in glob.glob(os.path.join(base, "*", "incremental")) + glob.glob(os.path.join(base, "*", "*", "incremental")):
            cold = [c for c in subdirs(profile) if now - os.path.getmtime(c) > INCR_DAYS * DAY]
            r.remove_all(cold, f"incremental dir(s) untouched {INCR_DAYS:g} d in {profile}")

    # 4. other worktrees' build dirs
    for wt in worktrees:
        if os.path.abspath(wt) == root:
            continue
        for d in build_dirs(wt):
            if now - last_used(d) > WT_IDLE_DAYS * DAY:
                r.remove(d, f"worktree build idle {(now - last_used(d)) / DAY:.0f} d")

    # 5. our scratch
    for p in glob.glob(os.path.join(scratch, SCRATCH_PREFIX + "*")):
        if now - os.path.getmtime(p) > SCRATCH_DAYS * DAY:
            if holds_unpushed(p):
                r.say(f"auto-reclaim: keep   {p} (idle, but it holds commits its remotes do not)")
            else:
                r.remove(p, f"scratch idle {SCRATCH_DAYS:g} d")

    # 6. kernel source exports. No `podman` to ask (`mounted` None) ⇒ nothing is known unmounted ⇒ none go.
    try:
        committed = open(os.path.join(root, "tools", "core-rust.pin")).read().strip()
    except OSError:
        committed = ""
    if mounted is not None:
        stale = [
            d
            for d in subdirs(exports)
            if EXPORT.fullmatch(os.path.basename(d))
            and os.path.basename(d) != committed
            and d not in mounted
            and now - os.path.getmtime(d) > PIN_IDLE_H * HOUR
        ]
        r.remove_all(stale, f"kernel export(s) idle {PIN_IDLE_H:g} h")

    if r.freed:
        r.say(f"auto-reclaim: {'freed' if r.act else 'would free'} {r.freed / 1e9:.1f} GB (allocated)")


def host_facts(root):
    try:
        mounted = subprocess.run(["podman", "ps", "--format", "{{.Mounts}}"], capture_output=True, text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        mounted = None
    try:
        out = subprocess.run(["git", "-C", root, "worktree", "list", "--porcelain"], capture_output=True, text=True).stdout
    except OSError:
        out = ""
    return mounted, [l.split(" ", 1)[1] for l in out.splitlines() if l.startswith("worktree ")]


def self_test():
    """Every rule against a fake tree whose mtimes are set by hand: what goes, and what must stay."""
    home_scratch = os.path.expanduser("~/.cache/scratch")
    base = tempfile.mkdtemp(prefix=SCRATCH_PREFIX + "auto-reclaim-self-test-", dir=home_scratch if os.path.isdir(home_scratch) else None)
    try:
        now = time.time()
        root, scratch, exports, wt = (os.path.join(base, n) for n in ("repo", "scratch", "exports", "wt"))

        def make(path, age_h, lock=True):
            mark = os.path.join(path, "debug", ".cargo-lock") if lock else os.path.join(path, "f")
            os.makedirs(os.path.dirname(mark), exist_ok=True)
            open(mark, "w").write("x")
            t = now - age_h * HOUR
            for p in (mark, os.path.dirname(mark), path):
                os.utime(p, (t, t))
            return path

        os.makedirs(os.path.join(root, "tools"))
        open(os.path.join(root, "tools", "core-rust.pin"), "w").write("a" * 40 + "\n")
        expect_kept = [
            make(os.path.join(root, "target-pin-current"), 90),  # old, but this build uses it
            make(os.path.join(root, "target-publish"), 90),  # the publish build's own dir, never a pin
            make(os.path.join(root, "target-pin-fresh01"), 1),
            make(os.path.join(root, "target-pin-fresh02"), 2),
            make(os.path.join(root, "target", "debug", "incremental", "hot-crate"), 2, lock=False),
            make(os.path.join(wt, "src-tauri", "target"), 2),
            make(os.path.join(scratch, SCRATCH_PREFIX + "today"), 1, lock=False),
            make(os.path.join(scratch, "another-seats"), 30 * 24, lock=False),
            make(os.path.join(exports, "a" * 40), 90, lock=False),  # the committed pin
            make(os.path.join(exports, "c" * 40), 30, lock=False),  # mounted by a running container
            make(os.path.join(exports, "mirror.git"), 90 * 24, lock=False),
        ]
        expect_gone = [
            make(os.path.join(root, "target-pin-old1111"), 30),
            make(os.path.join(root, "src-tauri", "target-pin-old1111"), 30),
            make(os.path.join(root, "target-pin-fresh03"), 3),  # third most recent of three fresh: beyond PIN_KEEP
            make(os.path.join(root, "target-publish-pin-old2222"), 30),
            make(os.path.join(root, "target", "debug", "incremental", "cold-crate"), 4 * 24, lock=False),
            make(os.path.join(root, "target", "lint-canaries", "copy-left"), 30, lock=False),
            make(os.path.join(wt, "target"), 4 * 24),
            make(os.path.join(scratch, SCRATCH_PREFIX + "done"), 3 * 24, lock=False),
            make(os.path.join(exports, "b" * 40), 30, lock=False),
        ]
        held = make(os.path.join(scratch, SCRATCH_PREFIX + "held-clone"), 1, lock=False)
        subprocess.run(["git", "init", "-q", held], check=True)
        subprocess.run(["git", "-C", held, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "held"], check=True)
        t = now - 30 * 24 * HOUR
        os.utime(held, (t, t))
        expect_kept.append(held)  # idle a month, and it holds an unpushed commit
        mounted = f"[{os.path.join(exports, 'c' * 40)}:/src/entity-core-rust:ro]"
        reclaim(Reclaim(act=True, say=lambda _: None), root, "target-pin-current", now, scratch, exports, mounted, [root, wt])
        bad = [f"kept, should be gone: {p}" for p in expect_gone if os.path.exists(p)]
        bad += [f"removed, should stay: {p}" for p in expect_kept if not os.path.exists(p)]
        # No podman to ask: no export is known unmounted, so none goes.
        ro = make(os.path.join(scratch, SCRATCH_PREFIX + "read-only", "ro", "src"), 3 * 24, lock=False)
        os.chmod(ro, 0o555)
        os.chmod(os.path.dirname(ro), 0o555)
        t = now - 3 * 24 * HOUR
        os.utime(os.path.join(scratch, SCRATCH_PREFIX + "read-only"), (t, t))
        reclaim(Reclaim(act=True, say=lambda _: None), root, "target-pin-current", now, scratch, exports, mounted, [root])
        if os.path.exists(os.path.join(scratch, SCRATCH_PREFIX + "read-only")):
            bad.append("a scratch dir a test left read-only was not removed")
        orphan = make(os.path.join(exports, "d" * 40), 30, lock=False)
        reclaim(Reclaim(act=True, say=lambda _: None), root, "target", now, scratch, exports, None, [root])
        if not os.path.exists(orphan):
            bad.append("an export was removed with no podman to say it was unmounted")
        if bad:
            print("auto-reclaim self-test: FAIL\n  " + "\n  ".join(bad))
            return 1
        print(f"auto-reclaim self-test: OK ({len(expect_gone)} removed and {len(expect_kept) + 1} kept, as each rule says)")
        return 0
    finally:
        shutil.rmtree(base, onerror=writable_then_retry)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("root", nargs="?", default=".")
    ap.add_argument("--current", default="", help="the CARGO_TARGET this invocation builds in; never removed")
    ap.add_argument("--act", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        sys.exit(self_test())
    root = os.path.abspath(a.root)
    mounted, worktrees = host_facts(root)
    reclaim(
        Reclaim(a.act),
        root,
        os.path.basename(a.current.rstrip("/")),
        time.time(),
        os.path.expanduser("~/.cache/scratch"),
        os.path.expanduser("~/.cache/entity-browser-core-pin"),
        mounted,
        worktrees,
    )


if __name__ == "__main__":
    main()
