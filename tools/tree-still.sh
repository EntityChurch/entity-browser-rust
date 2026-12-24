#!/usr/bin/env bash
# tree-still — did the tree a gate was reading MOVE while it read it?
#
# A gate's result is evidence about ONE tree. Three times a session edited the tree under a running gate and
# had to throw the run away — a scripted edit, a `git stash` (12-17 (o)), and files written while `make lint`
# and `make test` compiled in the background (12-18 (a)) — and every time it was caught by the session
# remembering, not by anything that checks (memory `testing-and-the-gates`). This checks.
#
#   tools/tree-still.sh mark  <stamp>   record the tree's fingerprint before the gate
#   tools/tree-still.sh check <stamp>   after it: exit 3 if the tree moved, naming what to do
#
# The fingerprint: HEAD, the full diff against it (binary), and every untracked, not-ignored file's content.
# Ignored paths (target/, dist/) are the build's own output and do not count.
set -euo pipefail
cd "$(dirname "$0")/.."
fingerprint() {
    {
        git rev-parse HEAD
        git diff HEAD --binary
        git ls-files -z --others --exclude-standard | xargs -0 -r sha256sum
    } | sha256sum | cut -d' ' -f1
}
case "${1:-}" in
mark)
    mkdir -p "$(dirname "$2")"
    fingerprint >"$2"
    ;;
check)
    [[ -f "$2" ]] || { echo "tree-still: no mark at $2 — nothing to compare" >&2; exit 3; }
    if [[ "$(fingerprint)" != "$(cat "$2")" ]]; then
        echo "tree-still: ⛔ THE TREE CHANGED WHILE THIS GATE RAN — its result is about no single tree." >&2
        echo "  Something edited, stashed, checked out or created files mid-run. Re-run it on a still tree;" >&2
        echo "  never quote this run (memory testing-and-the-gates, 12-18 (a))." >&2
        exit 3
    fi
    ;;
*)
    echo "usage: tree-still.sh mark|check <stamp-file>" >&2
    exit 2
    ;;
esac
