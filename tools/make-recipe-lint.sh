#!/usr/bin/env sh
# make-recipe-lint — the publish staging recipe, expanded by make and parsed by sh, on every branch.
#
# ⛔ `7b8255a8` shipped `make site`, `site-serve`, `federation` and `tauri-bundle` broken for EVERY
# caller (meta `ROUTING-2026-12-15-a-…` MB-15a-1). The `PUBLISH_REPOS` loop in
# `stage_publish_sources` wrote `case "$$r" in *=*)` inside `$(if $(PUBLISH_REPOS),…)`: make reads
# the first unbalanced `)` as the end of the `$(if`, and the rest of the loop is emitted into every
# recipe as literal text — set or unset. `make test`, `make lint`, `make wasm` and `make lint-tauri`
# were all green, because **none of them expands a publish recipe.** A Makefile edit had no gate.
#
# This expands the staging recipe through the hidden `_publish-staging-recipe` target under
# `make -n` (prints, runs nothing), for every knob alone, all of them, none, and `VERIFY=1`, and:
#   1. `sh -n` parses what make produced — the leak above is a syntax error here;
#   2. each knob's `==> staging <KNOB>=` line is present when it is set and absent when not, so a
#      branch make silently swallowed (an `$(if)` closed early the other way) is red too.
# Falsified 2026-12-15 against `7b8255a8`'s recipe: red on all eight combinations.
#
# Host-side (make + sh, no container): the recipe it checks runs on the host too.
set -u
cd "$(dirname "$0")/.." || exit 2

KNOBS="INGEST APPS_DIST FEED GATHER PUBLISH_REPOS"
val() {
  case "$1" in
    GATHER) echo 'peerA@some/dir peerB@other/dir' ;;
    PUBLISH_REPOS) echo 'some/repo named=other/repo' ;;
    *) echo 'some/dir' ;;
  esac
}

fail=0
check() { # $1 = label, $2 = knobs set (space-separated), $3 = extra make args
  label=$1 set=$2 extra=$3
  args=""
  for k in $set; do args="$args $k='$(val "$k")'"; done
  # stdout only: the Makefile prints notices at parse time (`core-pin: …`) on stderr.
  out=$(eval "make -n -s --no-print-directory _publish-staging-recipe $args $extra" 2>/dev/null) || {
    echo "make-recipe-lint: FAIL [$label] make itself refused:"
    eval "make -n -s --no-print-directory _publish-staging-recipe $args $extra" 2>&1 | sed 's/^/    /'; fail=1; return; }
  if ! err=$(printf '%s\n' "$out" | sh -n 2>&1); then
    echo "make-recipe-lint: FAIL [$label] the expanded recipe does not parse:"
    echo "$err" | sed 's/^/    /'; fail=1; return
  fi
  case "$extra" in *VERIFY=1*) verify=1 ;; *) verify=0 ;; esac
  for k in $KNOBS; do
    case " $set " in *" $k "*) want=$((1 - verify)) ;; *) want=0 ;; esac
    if printf '%s\n' "$out" | grep -q "==> staging $k="; then have=1; else have=0; fi
    if [ "$want" != "$have" ]; then
      echo "make-recipe-lint: FAIL [$label] $k staging is $( [ $have = 1 ] && echo present || echo absent ), expected $( [ $want = 1 ] && echo present || echo absent )"
      fail=1
    fi
  done
}

check "none" "" ""
for k in $KNOBS; do check "$k alone" "$k" ""; done
check "all" "$KNOBS" ""
check "all, VERIFY=1" "$KNOBS" "VERIFY=1"

if [ $fail = 0 ]; then
  echo "make-recipe-lint: stage_publish_sources parses and stages exactly what is set (8 combinations)"
fi
exit $fail
