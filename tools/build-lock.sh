#!/usr/bin/env bash
# One build of this tree at a time. A second one REFUSES; it never waits.
#
# Earned 2026-11-11 (`B-130`): an agent's `make tauri-apps` started while the
# operator's `make tauri-apps-run` was mid-pipeline on the same checkout. Both
# wrote dist/ while one was compiling it into the desktop binary, and the
# desktop's WebView trapped one second after launch ("Out of bounds memory
# access"). No peer, no rendezvous. It looked like the product was broken.
#
# usage: tools/build-lock.sh <command…>   (the Makefile wraps its dist/ writers)
# Nested calls under one lock pass straight through (ENTITY_BUILD_LOCK is set).
set -u
LOCK="${ENTITY_BUILD_LOCK_FILE:-$(dirname "$0")/../.build.lock}"
if [ -n "${ENTITY_BUILD_LOCK:-}" ]; then
  exec "$@"
fi
exec 9>>"$LOCK"
if ! flock -n 9; then
  echo "!! another build of this checkout is already running — refusing, not queueing." >&2
  echo "   Two builds write the same dist/ and one compiles it into the desktop binary;" >&2
  echo "   running both produces a desktop that crashes at launch. Holder:" >&2
  cat "$LOCK" 2>/dev/null | sed 's/^/   /' >&2
  exit 1
fi
: > "$LOCK"
echo "pid $$  started $(date '+%F %T')  make ${*: -1}" >> "$LOCK"
ENTITY_BUILD_LOCK=1 "$@"
