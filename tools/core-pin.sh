#!/usr/bin/env bash
# core-pin — MATERIALIZE the sibling kernel at a named commit, so a build stops
#            depending on what another seat happens to have checked out.
#
# `build-pair.sh` made the pair OBSERVABLE and then REFUSABLE: it stamps
# `(our commit, entity-core-rust commit)` into the shell, and `CORE_RUST_REF`
# refuses a build whose sibling is not sitting on the ref you asked for. That is
# detection. It leaves the one case that actually bites on this box untouched:
# **we share a machine, and the other seat is often working in
# `entity-core-rust` right now.** Detection can only tell you to come back later.
#
# Worse, and nobody had written it down: `--check` runs BEFORE the build. A
# commit landing in the sibling mid-`make wasm` produces a mixed artifact with a
# green guard in front of it. Verification cannot close a race it runs before.
#
# **THE PIN POINT IS THE CONTAINER MOUNT, NOT THE SOURCE TREE.** Every
# containerized verb bind-mounts the parent meta dir at `$(CONTAINER_SRC_ROOT)` (default `/src/entity-systems`), so
# the thirty-three path deps (twenty-five in `Cargo.toml`, eight in
# `src-tauri/Cargo.toml`) resolve through `$(CONTAINER_SRC_ROOT)/entity-core-rust`.
# A SECOND `-v` over that subpath overlays it — verified, not assumed:
#
#     podman run -v /tmp/parent:/src -v /tmp/pin:/src/sib alpine cat /src/sib/who.txt
#     → PINNED
#
# So pinning costs **zero `Cargo.toml` edits, zero symlinks, and zero writes to
# the sibling's git**. Cargo is never told anything; it resolves the same paths
# it always did and finds different bytes there.
#
# **`git archive`, deliberately NOT `git worktree add`.** A worktree registers
# itself in the SIBLING's `.git/worktrees/`, which is a mutation of a repo that
# is not ours — AGENTS-STANDARD is explicit that a sibling's git is read-only
# from here — and it leaks entries into the other seat's `git worktree list`.
# That is not theoretical: `entity-core-rust` carries two stale `/tmp` worktrees
# marked `prunable` today, from sessions that are long over. `git archive` reads
# and never writes, and everything it produces lands in ONE cache directory,
# which `make core-pin-clean` empties.
#
# **That directory is OUTSIDE our tree** (`${XDG_CACHE_HOME:-~/.cache}/entity-browser-core-pin`,
# override with `CORE_PIN_ROOT`), and it used to be `.core-pin/` inside it. Moved
# 2026-09-15 because a whole second repository inside ours is read as OURS by
# every tool that walks the tree: `tools/vocab-lint.sh`'s analyzer globbed
# `*.rs` into `.core-pin/<sha>/extensions/query/` and reported `single-seat
# app/user` against this seat — a tag the kernel uses and we do not. gitignore
# hides a directory from git, not from `rglob`. The container mount is its own
# `-v`, so the build never needed the pin inside the parent mount.
#
# **The pin is keyed by resolved COMMIT, never by the ref you typed.** Passing
# `CORE_RUST_REF=dev` pins to the commit `dev` names *at the moment you ask*; if
# `dev` moves, that is a different commit and therefore a different pin. Reuse is
# then automatic and can never be wrong, because the directory name IS the
# identity of its contents.
#
# **Extraction is atomic.** A `podman` interrupted mid-`tar` would otherwise
# leave a half-tree that looks materialized and builds nonsense; we extract into
# a scratch dir and `mv` it into place, so a pin directory either does not exist
# or is complete.
#
# ---------------------------------------------------------------------------
# CORE_RUST_PATCH — BUILD *OUR* PATCH TO *THEIR* BINDINGS, WITHOUT WRITING TO
#                   THEIR TREE.
#
# `bindings/{sdk,shell,wasm-worker-*}` in entity-core-rust is ours to fix
# (AGENTS.md), and the counterpart routinely answers an ask with *"yours to
# patch; we review the patch"* — `K-13`/`K-14` in their
# `ROUTING-2026-11-05-b-…` says it in as many words. But AGENTS-STANDARD's
# golden rule is that a sibling's git is READ-ONLY from here, and the gate they
# name for such a patch is `make wasm`. Those two had no intersection: the only
# way to compile a patch was to write it into their working copy, which is the
# thing the rule forbids — and which is also how this box has twice produced a
# measurement reproducible from no commit in either repo
# (`memory/cross-repo-routing-and-claims`).
#
# So the patch lives in OUR tree, committed, at `tools/core-patches/*.patch`,
# and is applied to the EXPORT — `git archive` output we own, inside our own
# cache — never to the sibling. The sibling's git is still only ever read.
#
# **THE PIN IDENTITY BECOMES THE PAIR `(their commit, our patch bytes)`**, and
# the directory is named for both: `<sha>+p<sha256-of-patch[0:7]>`. That is not
# cosmetic. A patched build sharing a name with the unpatched commit would
# collide in the pin cache AND in `target-pin-<tag>`, and `build-pair.sh` would
# stamp the artifact with a commit that does not contain the code it was built
# from — the strongest-sounding provenance in the repo, attached to the one
# build nobody can reproduce. `+p` cannot occur in a sha, so a tag carrying one
# is unmistakably not a commit.
#
# ⚠ **A patch is not a landing.** The counterpart has to commit it before
# anything of ours may depend on the symbols it adds; until then our consumer
# half stays unwritten, because a `make wasm` that is green only under
# `CORE_RUST_PATCH=` is green on a kernel that does not exist yet.
# ---------------------------------------------------------------------------
#
# Usage:
#   core-pin.sh --bump      → fetch core-rust dev into our mirror, show what moved, rewrite tools/core-rust.pin
#   core-pin.sh --resolve   → print the full sha CORE_RUST_REF names (no I/O)
#   core-pin.sh --ensure    → materialize if needed; print the host path
#   core-pin.sh --prune     → remove every materialized pin SOURCE (~13 MB each)
#   core-pin.sh --prune-builds [--yes]
#                           → the OTHER half: the per-pin BUILD dirs in our tree
#                             (`<TARGET_DIR>-pin-<sha7>`, ~23 GB each). Dry run
#                             unless `--yes`. Keeps the pin CORE_RUST_REF names.
#   core-pin.sh             → say what is pinned and what is on disk
#
# ⛔ WHY `--prune-builds` EXISTS, measured 2026-11-03. `--prune` empties the
# source cache and prints *"removed N materialized pin(s)"* — which reads as
# *the pins are reclaimed* while the expensive half is untouched and invisible
# to it. Each pin also owns `target-pin-<sha7>`, `src-tauri/target-pin-<sha7>`
# and `target-publish-pin-<sha7>` **inside this tree**, because
# `CARGO_TARGET = $(TARGET_DIR)$(CORE_PIN_SUFFIX)` (Makefile:241) gives every
# pin its own cargo target root — which is the whole point: it is what keeps
# two pins' artifacts from overwriting each other. Nothing ever collected them.
# **Thirteen retired pins held 86 GB on this box** while `--prune`'s accounting
# said the pins were 13 MB apiece. A cleanup command that reports success over
# the cheap half of what it names is worse than no command.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/.." && pwd)"
# Same rule as `build-pair.sh`: resolve from THIS SCRIPT's location, never from
# `cwd`. The sibling sits beside the repo root in the host checkout and in the
# build image's bind mount alike, so `<script>/../..` is a stable answer where
# `../entity-core-rust` is a claim about who invoked us.
sibling="$(cd "$root/.." 2>/dev/null && pwd)/entity-core-rust"
pin_root="${CORE_PIN_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/entity-browser-core-pin}"

say() { printf '%s\n' "$1" >&2; }

# KiB → a unit a person reads. Integer GB alone reports a 424 MB reclaim as
# "0 GB", which is a true number that reads as "nothing to do".
human() {
    if [ "$1" -ge 1048576 ]; then printf '%s GB' "$(( $1 / 1048576 ))"
    else printf '%s MB' "$(( $1 / 1024 ))"; fi
}

# The patch half of the pin identity, or empty when no patch is asked for.
# Keyed by the patch's CONTENT, so editing a patch file is a different pin and
# can never reuse the previous one's export or its build dir.
patch_id() {
    local p="${CORE_RUST_PATCH:-}"
    [ -z "$p" ] && return 0
    # Resolve relative to the repo root, not to cwd — same rule as `sibling`.
    case "$p" in /*) ;; *) p="$root/$p" ;; esac
    if [ ! -f "$p" ]; then
        say "core-pin: REFUSED — CORE_RUST_PATCH=$CORE_RUST_PATCH is not a readable file."
        say "          Patches live in tools/core-patches/ and are committed; a path"
        say "          that does not resolve would otherwise build as if unpatched."
        return 1
    fi
    printf '%s' "$(sha256sum "$p" | cut -c1-7)"
}

# `<sha>` or `<sha>+p<patch7>` — the full identity of a pin, and the name of its
# directory. One expression, used for the export path, the keep-marker in
# --prune-builds and the status output.
pin_identity() {
    local sha="$1" pid
    pid=$(patch_id) || return 1
    if [ -n "$pid" ]; then printf '%s+p%s' "$sha" "$pid"; else printf '%s' "$sha"; fi
}

resolve() {
    local ref="${CORE_RUST_REF:-}" sha
    if [ -n "${CORE_RUST_PATCH:-}" ] && [ -z "$ref" ]; then
        say "core-pin: REFUSED — CORE_RUST_PATCH is set and CORE_RUST_REF is not."
        say "          A patch has to have a base commit, and 'whatever is checked out'"
        say "          is not one: the result would be unreproducible by construction."
        return 1
    fi
    if [ -z "$ref" ]; then
        say "core-pin: CORE_RUST_REF is not set — nothing to pin."
        return 1
    fi
    if [ ! -d "$sibling/.git" ] && ! git -C "$sibling" rev-parse --git-dir >/dev/null 2>&1; then
        say "core-pin: REFUSED — $sibling is not a git checkout."
        say "          A pin is a commit, and there is no repository here to name one in."
        return 1
    fi
    # `^{commit}` so a tag or a branch resolves to the commit it points at and a
    # tree-ish that is not a commit is refused rather than silently accepted.
    sha=$(git -C "$sibling" rev-parse --verify "${ref}^{commit}" 2>/dev/null || true)
    if [ -z "$sha" ]; then
        # ⛔ CR-14c-2 (core-rust `-14-c` §1, 2026-12-14): this used to say *"Fetch it there first"*,
        # and the only hand left to do that was the OPERATOR's — every time we pushed to their `dev`
        # ahead of their next session. The sibling stays read-only; the ref comes from OUR mirror.
        sha=$(mirror_resolve "$ref") || {
            say "core-pin: REFUSED — CORE_RUST_REF=$ref resolves neither in entity-core-rust nor in"
            say "          our mirror ($mirror) after fetching it from our landing clone and from origin."
            say "          A ref that exists nowhere is a typo or an unpushed commit."
            return 1
        }
    fi
    printf '%s' "$sha"
}

# The bare mirror WE own (`$pin_root/mirror.git`). Fetched from our own landing clone first (a commit we
# are about to push exists only there), then from the sibling's `origin` URL. Never writes the sibling.
mirror="$pin_root/mirror.git"
landing_clone="${CORE_PIN_CLONE:-${XDG_CACHE_HOME:-$HOME/.cache}/scratch/browser-rust-core-clone}"
mirror_resolve() {
    local ref="$1" sha url
    if [ ! -d "$mirror" ]; then
        mkdir -p "$pin_root"
        git init -q --bare "$mirror" || return 1
    fi
    sha=$(git -C "$mirror" rev-parse --verify -q "${ref}^{commit}" 2>/dev/null || true)
    if [ -z "$sha" ]; then
        if git -C "$landing_clone" rev-parse --git-dir >/dev/null 2>&1; then
            git -C "$mirror" fetch -q "$landing_clone" '+refs/heads/*:refs/remotes/clone/*' >&2 || true
            sha=$(git -C "$mirror" rev-parse --verify -q "${ref}^{commit}" 2>/dev/null || true)
        fi
        url=$(git -C "$sibling" remote get-url origin 2>/dev/null || true)
        if [ -z "$sha" ] && [ -n "$url" ]; then
            say "core-pin: fetching $ref into our mirror from $url"
            git -C "$mirror" fetch -q "$url" '+refs/heads/*:refs/remotes/origin/*' '+refs/tags/*:refs/tags/*' >&2 || true
        fi
        sha=$(git -C "$mirror" rev-parse --verify -q "${ref}^{commit}" 2>/dev/null || true)
    fi
    [ -n "$sha" ] && printf '%s' "$sha"
}

# Which repository holds `$1` — the sibling when it has it (no network), else our mirror.
git_src() {
    if git -C "$sibling" cat-file -e "$1^{commit}" 2>/dev/null; then printf '%s' "$sibling"
    else printf '%s' "$mirror"; fi
}

# ⭐ THE COMMITTED PIN (the operator, 2026-12-14 (c)): `tools/core-rust.pin` names the core-rust commit every
# `make` verb builds when `CORE_RUST_REF` is not given. It moves on purpose (`--bump`), never because the other
# seat committed or left its checkout mid-edit.
pin_file="$root/tools/core-rust.pin"

# The committed pin builds in the ONE shared target dir (`target/`), not a 30 GB `target-pin-<sha>` per commit.
# That is safe only because of this: when the pin that dir last built changes, the export's files are stamped
# NOW, so every source is newer than every artifact and cargo rebuilds the kernel crates instead of trusting an
# artifact built from another commit (the mtime hazard the per-pin dirs were made for, Makefile §CORE_RUST_REF).
# One marker for every target root: a switch makes them all rebuild, which is conservative and never stale.
claim_default() {
    local identity="$1" dest="$2" marker="$pin_root/.default-pin"
    if [ "$(cat "$marker" 2>/dev/null)" != "$identity" ]; then
        find "$dest" -exec touch -h {} +
        printf '%s\n' "$identity" >"$marker"
        say "core-pin: the committed pin is ${identity:0:7} now — its files stamped NOW, so the kernel crates rebuild"
    fi
}

# How far the pin trails core-rust `dev`, as of our mirror's last fetch. Said on every pinned build, so a
# stale pin is never silent; `--bump` is what moves it.
lag_note() {
    local sha="$1" head n
    head=$(git -C "$mirror" rev-parse -q --verify refs/remotes/origin/dev 2>/dev/null) || return 0
    n=$(git -C "$mirror" rev-list --count "$sha..$head" 2>/dev/null) || return 0
    if [ "$n" -gt 0 ]; then
        say "core-pin: ⚠ building core-rust @ ${sha:0:7}, $n commit(s) behind their dev (${head:0:7}, at our mirror's last fetch) — \`make core-bump\` moves it"
    fi
}

# ⛔ THE DISK CHECK, EARNED TWICE (2026-11-18 (f), 2026-12-13 (b)). Every pin owns a 2–27 GB target dir
# in this tree and nothing collects them (see `--prune-builds`). Both times /home reached 0 bytes mid-gate,
# and the second time `make test` read as a TEST failure (`No space left on device`) beside a lesson that
# already said so (`memory/build-and-release`). Memory did not stop the second; this runs on every pinned
# build. Below CORE_PIN_DISK_WARN_GB free it names the reclaim; below CORE_PIN_DISK_REFUSE_GB it refuses,
# because a build that cannot finish produces a red that means nothing.
disk_check() {
    local avail_kb gb warn="${CORE_PIN_DISK_WARN_GB:-40}" refuse="${CORE_PIN_DISK_REFUSE_GB:-10}" n
    avail_kb=$(df -Pk "$root" 2>/dev/null | awk 'NR==2 {print $4}')
    [ -n "$avail_kb" ] || return 0
    gb=$(( avail_kb / 1024 / 1024 ))
    [ "$gb" -lt "$warn" ] || return 0
    n=$(find "$root" -maxdepth 2 -type d -name '*-pin-*' 2>/dev/null | wc -l)
    say "core-pin: ⚠ ${gb} GB free on this tree's disk; ${n} pin build dir(s) here (the one in use among them)."
    say "          Reclaim the retired ones: make core-pin-clean-builds CORE_RUST_REF=<the pin you quote> YES=1"
    if [ "$gb" -lt "$refuse" ]; then
        say "core-pin: REFUSED — under ${refuse} GB free, a build here fails part-way and reads as a red."
        return 1
    fi
}

case "${1:-}" in
--bump)
    # Fetch core-rust into our mirror, say what moved, and write the pin. It does NOT build or commit: the
    # gates run on the new pair, and the pin file is committed with whatever the move took (D8).
    url=$(git -C "$sibling" remote get-url origin 2>/dev/null || true)
    [ -n "$url" ] || { say "core-pin: no origin URL in $sibling to fetch from"; exit 1; }
    [ -d "$mirror" ] || { mkdir -p "$pin_root"; git init -q --bare "$mirror"; }
    git -C "$mirror" fetch -q "$url" '+refs/heads/*:refs/remotes/origin/*' '+refs/tags/*:refs/tags/*' >&2
    to="${BUMP_TO:-refs/remotes/origin/dev}"
    new=$(git -C "$mirror" rev-parse --verify -q "${to}^{commit}") || { say "core-pin: $to does not resolve"; exit 1; }
    old=$(tr -d '[:space:]' <"$pin_file" 2>/dev/null || true)
    if [ "$new" = "$old" ]; then
        say "core-pin: tools/core-rust.pin is already core-rust dev (${new:0:7}). Nothing to move."
        exit 0
    fi
    # Written FIRST: a reader that stops reading the log below (`| head`) kills this script by SIGPIPE, and
    # the move must not depend on anyone reading to the end of what it says.
    printf '%s\n' "$new" >"$pin_file"
    say "core-pin: tools/core-rust.pin ${old:0:7} → ${new:0:7}. What moved:"
    git -C "$mirror" log --oneline --no-decorate "$old..$new" >&2 || true
    say ""
    say "  in what we build against (bindings/ core/ extensions/):"
    git -C "$mirror" diff --stat "$old" "$new" -- bindings core extensions >&2 || true
    say ""
    say "  Next: make test && make wasm && make lint-tauri && make lint on the new pair, then commit"
    say "  tools/core-rust.pin together with whatever the move took. A red here is theirs or ours to name, never to skip."
    ;;

--resolve)
    resolve
    printf '\n'
    ;;

--ensure)
    disk_check || exit 1
    sha=$(resolve)
    identity=$(pin_identity "$sha")
    dest="$pin_root/$identity"
    if [ -d "$dest" ]; then
        say "core-pin: reusing $identity (already materialized)"
        if [ "${CORE_PIN_DEFAULT:-}" = 1 ]; then claim_default "$identity" "$dest"; lag_note "$sha"; fi
        printf '%s\n' "$dest"
        exit 0
    fi
    mkdir -p "$pin_root"
    # Scratch dir beside the destination so the `mv` is a rename within one
    # filesystem — an atomic publish, not a copy that can be interrupted.
    scratch="$pin_root/.staging-$identity.$$"
    rm -rf "$scratch"
    mkdir -p "$scratch"
    # No submodules and no `export-ignore` attributes in this repo (checked), so
    # `git archive` of a commit is a faithful tree. It reads the object store and
    # never touches the working tree, so the other seat can be mid-edit, mid-
    # rebase, or mid-anything, and this still produces exactly that commit.
    if ! git -C "$(git_src "$sha")" archive --format=tar "$sha" | tar -x -C "$scratch"; then
        rm -rf "$scratch"
        say "core-pin: REFUSED — could not export $sha from entity-core-rust."
        exit 1
    fi
    # Our patch, onto OUR export. `--check` first so a refusal leaves no
    # partially-patched tree to be `mv`'d into place — same reason the export
    # itself is staged: a pin directory is complete or absent, never halfway.
    if [ -n "${CORE_RUST_PATCH:-}" ]; then
        patch_file="$CORE_RUST_PATCH"
        case "$patch_file" in /*) ;; *) patch_file="$root/$patch_file" ;; esac
        if ! (cd "$scratch" && git apply --check "$patch_file"); then
            rm -rf "$scratch"
            say "core-pin: REFUSED — $CORE_RUST_PATCH does not apply to ${sha:0:7}."
            say "          The base moved under the patch. Re-cut it against this commit;"
            say "          a force-applied patch would build something nobody authored."
            exit 1
        fi
        if ! (cd "$scratch" && git apply "$patch_file"); then
            rm -rf "$scratch"
            say "core-pin: REFUSED — $CORE_RUST_PATCH passed --check and then failed to apply."
            exit 1
        fi
        say "core-pin: applied $CORE_RUST_PATCH to the export (NOT to the sibling checkout)"
    fi
    mv "$scratch" "$dest"
    if [ "${CORE_PIN_DEFAULT:-}" = 1 ]; then claim_default "$identity" "$dest"; lag_note "$sha"; fi
    say "core-pin: materialized entity-core-rust @ ${sha:0:7}${identity#"$sha"} → $pin_root/${sha:0:7}…${identity#"$sha"}"
    printf '%s\n' "$dest"
    ;;

--prune)
    if [ ! -d "$pin_root" ]; then
        say "core-pin: nothing materialized."
        exit 0
    fi
    n=$(find "$pin_root" -mindepth 1 -maxdepth 1 -type d | wc -l)
    rm -rf "$pin_root"
    say "core-pin: removed $n materialized pin SOURCE export(s) (~13 MB each)."
    # Say what this did NOT do, in the same breath. The old message stopped at
    # the line above and was read as "the pins are gone" for eight weeks.
    if find "$root" -maxdepth 2 -type d -name '*-pin-*' 2>/dev/null | grep -q .; then
        say "core-pin: ⚠ the per-pin BUILD dirs in this tree are UNTOUCHED and are the"
        say "          expensive half (~23 GB each). Run: core-pin.sh --prune-builds"
    fi
    ;;

--prune-builds)
    # A pin build dir is `<TARGET_DIR>-pin-<sha7>`; TARGET_DIR is `target` by
    # default and is relocated per-target (`target-publish`, src-tauri's own),
    # so match the SUFFIX rather than enumerating the roots. Depth 2 covers the
    # repo root and `src-tauri/`, which is every place the Makefile puts one.
    keep=""
    if [ -n "${CORE_RUST_REF:-}" ]; then
        if sha=$(resolve); then
            # Must match the Makefile's CORE_PIN_TAG exactly, patch half
            # included — a keep-marker of the bare sha7 would keep the
            # UNPATCHED build dir and reclaim the one in use.
            identity=$(pin_identity "$sha")
            keep="-pin-${identity:0:7}${identity#"$sha"}"
            say "core-pin: keeping $keep (CORE_RUST_REF=$CORE_RUST_REF${CORE_RUST_PATCH:+, CORE_RUST_PATCH=$CORE_RUST_PATCH})"
        else
            say "core-pin: REFUSED — CORE_RUST_REF is set and does not resolve."
            say "          Refusing to choose what to keep from an unresolvable ref."
            exit 1
        fi
    else
        say "core-pin: no CORE_RUST_REF given, so no target-pin-* dir is kept: the committed pin"
        say "          (tools/core-rust.pin) builds in target/, which this never touches. Name a ref"
        say "          to keep the dir of a one-off pin your measurements are quoted at."
    fi
    found=0 total_kb=0
    while IFS= read -r d; do
        rel="${d#"$root"/}"
        case "$d" in *"$keep") [ -n "$keep" ] && { say "  keep    $rel"; continue; } ;; esac
        kb=$(du -sk "$d" 2>/dev/null | cut -f1)
        total_kb=$((total_kb + kb))
        found=$((found + 1))
        if [ "${2:-}" = "--yes" ]; then
            rm -rf "$d"
            say "  removed $rel  $(( kb / 1024 )) MB"
        else
            say "  would remove $rel  $(( kb / 1024 )) MB"
        fi
    done < <(find "$root" -maxdepth 2 -type d -name '*-pin-*' 2>/dev/null | sort)
    if [ "$found" -eq 0 ]; then
        say "core-pin: no retired pin build dirs."
    elif [ "${2:-}" = "--yes" ]; then
        say "core-pin: removed $found retired pin build dir(s), $(human "$total_kb")."
    else
        say "core-pin: $found retired pin build dir(s), $(human "$total_kb") — DRY RUN."
        say "          Re-run with --prune-builds --yes to remove them."
    fi
    ;;

"")
    if [ -n "${CORE_RUST_REF:-}" ]; then
        sha=$(resolve) || exit 1
        identity=$(pin_identity "$sha") || exit 1
        say "requested: CORE_RUST_REF=$CORE_RUST_REF → ${sha:0:7}"
        if [ -n "${CORE_RUST_PATCH:-}" ]; then
            say "           + CORE_RUST_PATCH=$CORE_RUST_PATCH → ${identity#"$sha"}"
            say "           ⚠ a patched pin is OUR edit to THEIR bindings, applied to the"
            say "             export only. Nothing of ours may depend on it until they commit it."
        fi
        [ -d "$pin_root/$identity" ] && say "           materialized" || say "           not yet materialized"
    else
        say "requested: (none) — builds use the live sibling checkout"
    fi
    if [ -d "$pin_root" ]; then
        say "on disk:"
        for d in "$pin_root"/*/; do
            [ -d "$d" ] || continue
            # Short sha PLUS the patch half. Cutting to 7 chars printed a
            # patched pin and its unpatched base as two identical rows — a
            # listing that cannot see the difference between the two things
            # this cache now holds.
            b="$(basename "$d")"
            case "$b" in
            *+p*) label="${b%%+p*}" && label="${label:0:7}+p${b##*+p}" ;;
            *) label="${b:0:7}" ;;
            esac
            say "  $label  $(du -sh "$d" 2>/dev/null | cut -f1)"
        done
    fi
    ;;

*)
    say "usage: core-pin.sh [--bump|--resolve|--ensure|--prune|--prune-builds [--yes]]"
    say "  env: CORE_RUST_REF=<ref>              the base commit (required to pin)"
    say "       CORE_RUST_PATCH=<file>           our patch to their bindings, applied"
    say "                                        to the EXPORT; needs CORE_RUST_REF"
    exit 2
    ;;
esac
