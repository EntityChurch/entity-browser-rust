#!/usr/bin/env bash
# structure-lint — the ratchet gate for two accumulating structural debts.
#
# Earned by REVIEW-CODE-ORGANIZATION-AND-MODULE-STRUCTURE-2026-11-14 (`B-147`),
# which measured both and found nothing stopping either. It counts:
#
#   src-root-modules — flat `.rs` files directly under src/. Was 42 in June and
#            137 in November while the subdirectory count went 6 → 9, so every
#            month of feature work landed in the root. The root is namespaced by
#            FILENAME PREFIX (`feed_*` 15, `peer_*` 7, `window_*` 6, `app_*` 5)
#            — a module system nobody spelled as one.
#
#   dead / unused — per file, the `#[…]` / `#![…]` ATTRIBUTE lines that suppress
#            `dead_code` or `unused_imports`. This is the blindfold: with every
#            one of them stripped in a throwaway worktree, the shipped wasm32
#            binary reports 260 dead-code warnings and ~110–126 items turn out to
#            be referenced by nothing in the repository — including all of
#            `composition.rs`, the substrate-inventory instrument AGENTS.md
#            mandates (review §7.4). `make lint` has no `-D warnings`, so clippy
#            cannot report any of it.
#
# ⛔ **A rise is NOT forbidden — it is made deliberate and reviewable.** A new
# module at the root, or a new suppression, is sometimes the right call mid-slice.
# The gate's job is that the choice appears in a diff with a name attached rather
# than as sediment. Going up on purpose:  ./tools/structure-lint.sh --update-baseline
# and say why in the commit message. Going DOWN is the point; ratchet it the same way.
#
# Why these are COUNTS and not a target of zero: `B-1`'s closing lesson — a
# ratchet is for a backlog you are paying down. The paydown is `B-147`, held for
# after the release. When a count reaches its floor, convert it to a reviewable
# list rather than leaving a permanent tolerance.
#
# ⚠ SCOPE, stated so nobody reads silence as coverage: `src/` and every library member's `src/`
# (`tools/members.py`, since 12-08 (i)). `src-tauri/`
# is a separate, workspace-excluded package with its own suite, and `tests/` and
# `tools/e2e/` are test trees where neither count means what it means here. A
# suppression added under those paths is INVISIBLE to this gate.
#
# ⚠ It counts ATTRIBUTE lines, not prose. 34 lines under src/ mention
# `dead_code` inside a comment (this repo documents heavily), and counting those
# would make the gate fire on a paragraph. The match therefore requires the line
# to start with `#[` / `#![` after optional indentation — OR with a bare
# `allow(`, which is the CONTINUATION line of a multi-line attribute. ⛔ That
# second case is not a nicety: the most consequential suppression in the repo is
#
#     #![cfg_attr(                                   <- no lint name on this line
#         not(target_arch = "wasm32"),
#         allow(dead_code, unused_imports)           <- no `#[` on this line
#     )]
#
# at the top of `src/lib.rs` (the crate root since plan P8), which blanks both lints for the whole native target. On a
# prefix-only match it is counted by NEITHER line, so a second one could be added
# and this gate would stay green — a check reporting clean while switched off,
# which is the failure mode this repo keeps paying for. Prose does not begin a
# line with a bare `allow(`; exactly one line in `src/` does, and it is that one.
#
# A single attribute naming both lints counts once in each column.
set -euo pipefail
cd "$(dirname "$0")/.."

BASELINE=tools/structure-lint-baseline.txt

report() {
    printf 'src-root-modules %d\n' "$(find src -maxdepth 1 -name '*.rs' | wc -l)"
    # Every member too (12-08 (i)): code moved into a package must not leave this gate's view.
    find src $(python3 tools/members.py | sed 's|$|/src|') -name '*.rs' | LC_ALL=C sort | while read -r f; do
        # Attribute lines only: `#[…]` / `#![…]` after optional indentation, plus
        # the bare-`allow(` continuation of a multi-line attribute (see header).
        attrs=$(grep -E '^[[:space:]]*(#!?\[|allow\()' "$f" || true)
        # A SUPPRESSION is an `allow`: `deny(dead_code)` is the floor, the opposite of a blindfold, and
        # counting it made the floor read as one more suppression (2026-11-22).
        attrs=$(grep 'allow' <<<"$attrs" || true)
        dead=$({ grep -c 'dead_code' <<<"$attrs" || true; })
        unused=$({ grep -c 'unused_imports' <<<"$attrs" || true; })
        # `grep -c` on empty input prints 0, but guard anyway.
        dead=${dead:-0}
        unused=${unused:-0}
        if ((dead + unused > 0)); then
            printf '%s dead=%d unused=%d\n' "$f" "$dead" "$unused"
        fi
    done
}

if [[ "${1:-}" == "--update-baseline" ]]; then
    report >"$BASELINE"
    echo "structure-lint: baseline updated ($BASELINE)"
    exit 0
fi

if [[ ! -f "$BASELINE" ]]; then
    echo "structure-lint: FAIL — no baseline; generate it: ./tools/structure-lint.sh --update-baseline" >&2
    exit 1
fi

if ! diff_out=$(diff -u "$BASELINE" <(report)); then
    echo "$diff_out" >&2
    cat >&2 <<'EOF'
structure-lint: FAIL — the structural counts diverged from the baseline
                (above: -baseline / +current).

  src-root-modules UP: a new flat module landed in src/. Prefer a directory —
      `feed_*`, `peer_*`, `window_*`, `app_*`, `file_*`, `boot_*` are all
      families already, and a 15-file prefix is a module waiting to be spelled.
      If the root really is right for it, ratchet and say why.

  dead= / unused= UP: a new `allow(dead_code)` / `allow(unused_imports)`. Before
      ratcheting, check which of the two cases this is:
        - the consumer genuinely lands later → ratchet, and put the SLICE in the
          trailing comment, not just "lands later". 49 of the existing ones say
          that, their slices are 2–5 months old, and the suppression is exactly
          what stopped anyone noticing (review §7.2).
        - the consumer is not coming → delete the code instead.

  Anything DOWN: you paid debt down. Ratchet it in the SAME commit:
      ./tools/structure-lint.sh --update-baseline

  Full analysis and the post-release plan:
      docs/architecture/reviews/REVIEW-CODE-ORGANIZATION-AND-MODULE-STRUCTURE-2026-11-14.md
      docs/plans/BACKLOG.md  `B-147`
EOF
    exit 1
fi

totals=$(awk '/^src-root-modules/ {r=$2; next}
              {for (i=2; i<=NF; i++) {split($i,kv,"="); t[kv[1]]+=kv[2]}}
              END {printf "src-root-modules=%d dead_code=%d unused_imports=%d", r, t["dead"], t["unused"]}' "$BASELINE")
echo "structure-lint: OK — matches baseline ($totals across $(($(wc -l <"$BASELINE") - 1)) files)"
