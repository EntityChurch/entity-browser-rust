#!/usr/bin/env bash
# dist-pair-check — is the bundle on disk made of the commits that are on disk?
#
# `build-stamp.sh` writes the pair INTO the artifact (`entity-build`,
# `entity-core-ref` in `index.html`). `build-pair.sh` reads the pair off the two
# CHECKOUTS. Until this file, nothing compared the two — so a `dist/` built an
# hour ago against a kernel that has since moved was indistinguishable, to every
# instrument we own, from one built thirty seconds ago.
#
# ── THE MEASUREMENT THAT PAID FOR THIS ───────────────────────────────────────
#
# 2026-10-01. Three Worker-arm e2e cells were red. The session built a careful
# A/B — same grid, same box, alternating runs, one worktree at the pre-session
# tip and one at HEAD — and used `SKIP_BUILD=1` on both arms so each reused its
# own `dist/`. The result was as clean as evidence ever looks: **OLD 3/3 green,
# CUR 3/3 red**, repeatable. The conclusion drawn — "a deterministic regression
# I introduced" — was false. `SKIP_BUILD=1` froze each arm's bundle at whenever
# it was last built, and `entity-core-rust` had gained three commits mid-session
# including an authorization change. The two arms differed by WHICH KERNEL THEY
# WERE COMPILED AGAINST, not by this repo's code. Rebuilt against one kernel:
# 4/4 and 2/2 green.
#
# Three rules were filed in `docs/agents/memory/method-how-we-measure.md`, and
# all three were PROSE: bracket a campaign with `make build-pair`, never
# `SKIP_BUILD=1` on an arm of a comparison, pin with `CORE_RUST_REF`. The
# promotion ladder in `METHODOLOGY.md` §3 is explicit that a rule with no
# enforcement point does not count, and the proof arrived the next session: the
# `dist/` sitting on this box was stamped `(7495c30b, c42ea0e-dirty)` while the
# checkouts read `(72406fbf, ba4c4e4)` — a DIRTY kernel half, three commits
# back, missing four `core/peer` files (`keepalive.rs`, `connection.rs`,
# `remote.rs`). That is the subsystem the liveness cells exercise. The trap was
# still armed, in the open, a day after being written up.
#
# ── WHY THIS IS NOT JUST "REFUSE ON ANY DRIFT" ───────────────────────────────
#
# The kernel moves several times a day — we share a machine with the seat that
# owns it — and most of those commits are documents. A check that refuses on any
# movement refuses constantly, which means the waiver gets set permanently, which
# means the gate is off while reading as on. So the drift is CLASSIFIED and the
# classes get different outcomes (AP40: different problems, different messages):
#
#   match         the artifact is made of what is on disk. Nothing to say.
#   docs          every changed path is a document — cannot affect the bundle.
#                 Informational. This is the common case and it stays quiet.
#   code          a changed path compiles, or we cannot prove it does not.
#                 MATERIAL. Under --strict this is a refusal.
#   dirty         a stamped half says `-dirty`. MATERIAL, and the worst class:
#                 those bytes are not reproducible from any commit, by anyone,
#                 so there is no diff to classify and never will be.
#   unresolvable  the stamped commit does not resolve in the checkout — history
#                 re-authored (we do that at every release boundary), or the
#                 bundle came from another box. MATERIAL: unclassifiable drift
#                 is assumed to be the expensive kind.
#   unstamped     no `entity-build` meta at all. Some targets build a dist
#                 without stamping it. Informational by default — the absence is
#                 a fact about the target, not evidence of drift.
#
# **Unknown classifies as MATERIAL, never as clean.** A checker that reports
# clean when it could not tell is the failure mode this whole file exists to
# close, one level up.
#
# ── THE DOCS TEST IS AN INVERSE, DELIBERATELY ────────────────────────────────
#
# A path is harmless only if we can NAME it harmless — `docs/**` or a top-level
# `*.md`. Everything else is material, including paths we have never seen. The
# tempting spelling is a material-pattern list (`*.rs`, `Cargo.toml`, `assets/`)
# and it is wrong in one direction that matters: the day the kernel adds a build
# input nobody here enumerated, a pattern list reports clean and an inverse
# reports material. Being wrong toward "rebuild" costs four minutes; being wrong
# toward "clean" cost a session and produced a confident false finding.
#
# Usage:
#   dist-pair-check.sh <dist-dir>            → report; exit 0 unless unreadable
#   dist-pair-check.sh <dist-dir> --strict   → exit 1 on any MATERIAL class
set -euo pipefail

dist="${1:?usage: dist-pair-check.sh <dist-dir> [--strict]}"
strict=0
[ "${2:-}" = "--strict" ] && strict=1

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/.." && pwd)"
# Same rule as `build-pair.sh` and `core-pin.sh`: resolve the sibling from THIS
# SCRIPT's location, never from `cwd`. `../entity-core-rust` is a claim about who
# invoked us; `<script>/../..` is a fact about where this repo sits.
sibling="$(cd "$root/.." 2>/dev/null && pwd)/entity-core-rust"
html="$dist/index.html"

say()  { printf '  %s\n' "$1" >&2; }
head_() { printf '%s\n' "$1" >&2; }

if [ ! -f "$html" ]; then
    echo "dist-pair-check: no $html — nothing to check." >&2
    exit 0
fi

meta() {
    # One tag, first match, content only. `grep -o` then strip — no XML parser
    # for four known tags written by a script in this repo.
    #
    # `|| true` IS LOAD-BEARING, and the falsification run is what found it: a
    # missing tag makes `grep` exit 1, `pipefail` propagates that to the command
    # substitution, and `set -e` then killed this script before it printed a
    # single line. The UNSTAMPED case — the one branch whose whole subject is
    # information being absent — was the one that could not run. An absent tag is
    # an answer here ("nobody recorded it"), never an error.
    local out
    out=$(grep -o "<meta name=\"$1\" content=\"[^\"]*\">" "$html" 2>/dev/null | head -1 || true)
    [ -n "$out" ] || return 0
    printf '%s' "$out" | sed -E 's/.*content="([^"]*)".*/\1/'
}

stamped_app=$(meta entity-build)
stamped_core=$(meta entity-core-ref)

# The live pair, from the one place that expresses it.
live_pair=$("$here/build-pair.sh")
live_app=${live_pair%% *}
live_core=${live_pair##* }

material=0

# Classify ONE half. Takes the stamped value, the live value, the checkout to
# diff in, and a label. Sets `material` on the expensive classes.
classify() {
    local stamped="$1" live="$2" repo="$3" label="$4"
    local base changed docs_only

    if [ -z "$stamped" ]; then
        say "$label: UNSTAMPED — this dist carries no provenance for that half."
        # An `if`, NOT `[ "$strict" = 1 ] && material=1`. That spelling evaluates
        # to 1 when strict is off, and under `set -e` a bare failing `&&` list
        # outside a condition aborts the script — so the INFORMATIONAL run died
        # at the first half and never classified the second. Second instance of
        # the same shape in this file (see `meta`): the quiet path is the one
        # that breaks, because nobody reads the exit code of a quiet run.
        if [ "$strict" = 1 ]; then material=1; fi
        return
    fi

    case "$stamped" in
        *-dirty)
            say "$label: DIRTY at ${stamped%-dirty} — the bundle was built from"
            say "        uncommitted bytes. There is no commit that reproduces them and"
            say "        no diff to classify, so this cannot be shown to be harmless."
            material=1
            return
            ;;
        unknown)
            say "$label: the build could not read that checkout (stamped 'unknown')."
            say "        Nothing downstream can tell which commit these bytes came from."
            material=1
            return
            ;;
    esac

    # Strip our own `-dirty` suffix off the LIVE side before comparing: a dirty
    # working tree is `build-pair --check`'s subject, not ours. We are asking a
    # narrower question — is the artifact made of the same COMMITS — and
    # answering it is still useful on a tree somebody is mid-edit in.
    local live_commit=${live%-dirty}

    base=$(git -C "$repo" rev-parse --verify "${stamped}^{commit}" 2>/dev/null || true)
    if [ -z "$base" ]; then
        say "$label: stamped $stamped does not resolve in $repo."
        say "        Either that history was re-authored (we do that at a release"
        say "        boundary) or this dist came from another machine. The drift"
        say "        cannot be classified, so it counts as material."
        material=1
        return
    fi

    if git -C "$repo" diff --quiet "$base" "$live_commit" 2>/dev/null; then
        say "$label: match ($stamped)"
        return
    fi

    changed=$(git -C "$repo" diff --name-only "$base" "$live_commit" 2>/dev/null || true)
    if [ -z "$changed" ]; then
        # Different commits, identical trees — a re-author or an empty commit.
        say "$label: $stamped → ${live_commit:0:7}, identical trees."
        return
    fi

    # THE INVERSE (see the header): docs-only is the only harmless answer, and a
    # path has to be NAMED harmless to qualify.
    docs_only=1
    while IFS= read -r p; do
        [ -z "$p" ] && continue
        case "$p" in
            docs/*|*.md) ;;
            *) docs_only=0; break ;;
        esac
    done <<EOF
$changed
EOF

    if [ "$docs_only" = 1 ]; then
        say "$label: $stamped → ${live_commit:0:7}, documents only ($(printf '%s\n' "$changed" | wc -l | tr -d ' ') file(s)) — cannot affect the bundle."
        return
    fi

    say "$label: $stamped → ${live_commit:0:7} — CODE MOVED."
    printf '%s\n' "$changed" | grep -vE '^docs/|\.md$' | head -6 | while IFS= read -r p; do
        say "          $p"
    done
    local n
    n=$(printf '%s\n' "$changed" | grep -vcE '^docs/|\.md$' || true)
    [ "${n:-0}" -gt 6 ] && say "          … and $((n - 6)) more"
    material=1
}

head_ "dist-pair-check: $dist"
head_ "  stamped (${stamped_app:-?}, ${stamped_core:-?})   on disk ($live_app, $live_core)"

classify "$stamped_app"  "$live_app"  "$root"    "this repo"
classify "$stamped_core" "$live_core" "$sibling" "entity-core-rust"

if [ "$material" = 0 ]; then
    head_ "dist-pair-check: ok — this bundle is made of what is on disk."
    exit 0
fi

head_ ""
head_ "dist-pair-check: this dist does NOT correspond to the checkouts on disk."
say "Anything measured against it is a measurement of a build nobody can name."
say "This is the shape of the 2026-10-01 false regression: a clean, repeatable"
say "A/B whose arms differed by kernel-at-build-time rather than by our code."
say ""
say "Rebuild (drop SKIP_BUILD=1), or pin the kernel for the whole campaign:"
say "    make wasm CORE_RUST_REF=$live_core"
say "and bracket the campaign with \`make build-pair\`."

if [ "$strict" = 1 ]; then
    say ""
    say "Refusing (--strict). DIST_PAIR_OK=1 waives this if you know why it is safe."
    [ "${DIST_PAIR_OK:-}" = "1" ] || exit 1
    say "DIST_PAIR_OK=1 — proceeding on a bundle that does not match the tree."
fi
exit 0
