#!/usr/bin/env sh
# agents-size-lint — the tier-0 loader budget, as a gate instead of a sentence.
#
# `AGENTS-STANDARD.md` sets a hard size budget on the two always-loaded files:
#
#     AGENTS.md          <= 30 KiB
#     AGENTS-STANDARD.md <= 24 KiB
#     "measured in bytes, not lines ... Each cap governs its own file on disk,
#      not the sum an agent loads -- the binding constraint is a loader that
#      reads AGENTS.md alone and truncates above 32 KiB."
#
# ⚠⚠ THAT RULE HAD NO ENFORCEMENT POINT, AND IT WAS 79 BYTES FROM BREAKING.
# Measured 2026-10-29: `AGENTS.md` at `33601ee4` was **30641** bytes against a
# 30720-byte cap. The very next session to ratify a discipline pushed it 771
# bytes over, and nothing noticed -- not `make lint`, not the tree-hygiene
# linter, not a test. The failure mode is the worst kind available here: the
# loader does not error, it **TRUNCATES**, so the guidance an agent is working
# from quietly stops including the end of the file. A rule whose violation
# silently removes the rules is exactly the thing that needs a gate.
#
# The standard's own words: *"A discipline with no enforcement point does not
# count -- name the file, grep, lint rule, or gate test."* This is the lint
# rule. It is general to every repo in the ecosystem, so it is offered upstream
# rather than kept as a local quirk (`AGENTS-STANDARD.md`'s change process).
#
# Two thresholds, deliberately:
#   * over the cap  -> FAIL. Non-negotiable; the loader truncates.
#   * under $WARN_AT bytes of headroom -> WARN, loudly, with the number.
# The warning is the point. A hard cap with no approach warning hands the
# failure to whoever happens to add the next paragraph, which is how this one
# was earned.
set -eu

WARN_AT=${AGENTS_SIZE_WARN_AT:-1024}
status=0
warned=0

check() {
  file=$1
  cap=$2
  if [ ! -f "$file" ]; then
    echo "agents-size-lint: FAIL -- $file is missing (it is a tier-0, always-loaded file)"
    status=1
    return
  fi
  size=$(wc -c < "$file" | tr -d ' ')
  headroom=$((cap - size))
  if [ "$headroom" -lt 0 ]; then
    echo "agents-size-lint: FAIL -- $file is $size bytes, cap $cap, OVER BY $((-headroom))"
    echo "    The loader does not error on this, it TRUNCATES: the end of the file"
    echo "    silently stops reaching the agent. Do not raise the cap -- move content"
    echo "    out. A tier-0 file NAMES a trigger; it does not carry the content, so any"
    echo "    paragraph that could be replaced by \"when X, open Y\" should be. The usual"
    echo "    destinations are docs/agents/memory/<area>.md and the discipline charter."
    status=1
  elif [ "$headroom" -lt "$WARN_AT" ]; then
    echo "agents-size-lint: WARN -- $file is $size bytes, cap $cap, only $headroom bytes left"
    echo "    Reclaim room in the SAME change that needs it, rather than leaving the"
    echo "    break for whoever adds the next paragraph (which is how this gate was earned)."
    warned=1
  else
    echo "agents-size-lint: OK -- $file $size/$cap bytes ($headroom to spare)"
  fi
}

# The caps are AGENTS-STANDARD.md's, quoted above. Hard-coded rather than parsed
# out of the prose: a gate that reads its own threshold from the document it is
# policing can be switched off by an edit to that document.
check AGENTS.md 30720
check AGENTS-STANDARD.md 24576

if [ "$status" -ne 0 ]; then
  echo "agents-size-lint: FAILED"
  exit 1
fi
if [ "$warned" -ne 0 ]; then
  echo "agents-size-lint: OK (with warnings)"
fi
exit 0
