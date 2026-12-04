#!/bin/sh
# Run independent checks at once; print each one's output whole, in the order given;
# exit non-zero if ANY failed, naming every one that did.
#
#   ./tools/run-parallel.sh './tools/ui-lint.sh' 'python3 tools/x.py' …
#
# For `make lint`'s linter tail: 7.5 s of a 7.9 s no-op lint ran them one after
# another (2026-11-12, B-132). And a `&&` chain stopped at the first red, so a
# second red was found only on the next run — this reports all of them.
dir="$(mktemp -d)" || exit 2
trap 'rm -rf "$dir"' EXIT
i=0
for cmd; do
  i=$((i + 1))
  ( sh -c "$cmd" > "$dir/$i.out" 2>&1; echo $? > "$dir/$i.rc" ) &
done
wait
i=0; failed=""
for cmd; do
  i=$((i + 1))
  cat "$dir/$i.out"
  rc="$(cat "$dir/$i.rc")"
  [ "$rc" = 0 ] || failed="$failed
    $cmd  (exit $rc)"
done
if [ -n "$failed" ]; then
  echo "run-parallel: FAILED:$failed" >&2
  exit 1
fi
