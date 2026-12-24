#!/usr/bin/env bash
# rig.sh — the whole cross-implementation live-feed run: a workbench-go peer, a
# real browser, and one WebSocket between them.
#
#   bash tools/e2e/crossimpl-live/rig.sh            # set up, run the gate, keep up
#   bash tools/e2e/crossimpl-live/rig.sh teardown    # remove all three containers
#
# Three containers and nothing else:
#
#   · xi-live-author — THEIR `entity-shell`, a ws listener, N posts (go_author.sh)
#   · xi-live-dist   — `tools/cors-serve.py` over `dist/`, the bytes the browser loads
#   · xi-live-fx     — one Selenium Firefox, which reaches both over host networking
#
# **Every process is a container, and that is a constraint rather than a
# preference.** This box's agent policy forbids `kill`/`pkill` outright — a sweep
# is not local to one seat here — so a rig that starts a host daemon is a rig that
# cannot stop what it started. Under podman the whole lifecycle is `podman run -d`
# / `podman rm -f`. It also happens to be `AGENTS.md`'s standing rule (the host
# supplies `make` + `podman`; targets run in the image), so the policy and the
# doctrine agree.
#
# No podman network is created: the browser needs the HOST's ports, not another
# container's, so `--network host` on the two servers plus
# `host.containers.internal` from the browser is the whole topology. That is a
# smaller rig than `webrtc-rung1`'s on purpose — a shared bridge exists there
# because two browsers must reach each other, and every extra moving part here
# would be another way for the gate to fail for a reason that is not the claim.
#
# PORTS ARE DISJOINT FROM EVERY OTHER RIG HERE, deliberately: 8095 (dist), 4458
# (grid), 9311 (the Go author). `make e2e-worker` holds 8092, the WebRTC rig
# 8092/4071/4446/4447, `make serve` 8480, http-poll 9201. The WebRTC rig's
# `RTC_SLOT` note is the reason — a shared port between two gates is not a
# collision hazard, it is a demolition one, and the victim reads it as a product
# defect. `XI_SLOT=1..9` moves all three ports, all three container names and the
# Go author's state dir together.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
FX_IMG="${XI_FX_IMG:-docker.io/selenium/standalone-firefox:149.0.2-geckodriver-0.36.0-20260404}"
IMAGE="${XI_IMAGE:-entity-browser-rust-build}"
PARENT="$(dirname "$PWD")"
# Where PARENT is mounted in the container: the Makefile passes its `CONTAINER_SRC_ROOT` (meta `-09-c` MF-09c-2).
CONTAINER_SRC_ROOT="${CONTAINER_SRC_ROOT:-/src/entity-systems}"

SLOT="${XI_SLOT:-0}"
case "$SLOT" in ''|*[!0-9]*) echo "!! XI_SLOT must be 0-9 (got '$SLOT')" >&2; exit 1 ;; esac
[ "$SLOT" -gt 9 ] && { echo "!! XI_SLOT must be 0-9 (got $SLOT)" >&2; exit 1; }
SFX=""; [ "$SLOT" -ne 0 ] && SFX="-$SLOT"
STRIDE=$(( SLOT * 10 ))

DISTPORT=$(( 8095 + STRIDE ))
GRIDPORT=$(( 4458 + STRIDE ))
CTR_FX="xi-live-fx$SFX"
CTR_DIST="xi-live-dist$SFX"
STATE="$PWD/target/crossimpl-live/slot$SLOT"
ENVFILE="$STATE/author.env"

teardown() {
  echo ">> teardown (slot $SLOT)"
  podman rm -f "$CTR_FX" "$CTR_DIST" >/dev/null 2>&1 || true
  bash "$HERE/go_author.sh" down 2>/dev/null || true
  echo ">> done (the Go author's store is kept — \`go_author.sh clean\` deletes it)"
}

if [ "${1:-}" = "teardown" ]; then teardown; exit 0; fi

command -v podman >/dev/null 2>&1 || { echo "!! no podman on this host"; exit 1; }
podman image exists "$IMAGE" || { echo "!! image $IMAGE missing — run \`make image\`"; exit 1; }
mkdir -p "$STATE"

# --- dist/, and WHICH dist/ --------------------------------------------------
# The pair check, not a file test. A bundle built against a different kernel than
# the one on disk is the shape of the 2026-10-01 false regression, and a
# cross-impl result is exactly the kind that gets quoted later.
#
# ⚠ **Two different facts, and only ONE of them refuses here.**
#   · the KERNEL moved under the bundle → REFUSE. The result would be a
#     measurement of a build nobody can name, which is the whole lesson.
#   · OUR tree is dirty → SAY SO, loudly, and run. This is the normal state of a
#     session that is building the gate it is running, and refusing would make
#     the rig unusable exactly when it is being written. The dirty ref is carried
#     into the gate's own output, so a number taken from a dirty tree says so
#     wherever it is quoted. `dist-pair-check.sh` is advisory by design (it exits
#     0 either way) so the discrimination has to happen here, on its text.
[ -f dist/index.html ] || { echo "!! dist/ not built — run \`make wasm\`"; exit 1; }
echo "── build posture ───────────────────────────────────────────"
PAIR_OUT=$(./tools/dist-pair-check.sh dist 2>&1 || true)
echo "$PAIR_OUT" | sed 's/^/   /'
if ! grep -q "entity-core-rust: match" <<<"$PAIR_OUT"; then
  echo "!! the kernel this bundle was built against is NOT the one on disk."
  echo "   A cross-impl claim measured here names no commit pair. Rebuild with"
  echo "   \`make wasm\`, or pin the kernel for the campaign with CORE_RUST_REF."
  exit 1
fi
XI_PAIR=$(sed -n 's/.*stamped (\([^)]*\)).*/\1/p' <<<"$PAIR_OUT" | head -1)
case "$XI_PAIR" in
  *dirty*) echo "   ⚠ OUR tree is DIRTY — this run measures uncommitted bytes ($XI_PAIR)."
           echo "     Fine for iterating; commit before quoting the result anywhere." ;;
esac
export XI_PAIR
echo "────────────────────────────────────────────────────────────"

# --- the Go author -----------------------------------------------------------
# Its stdout is KEY=value and nothing else; the same guard `make crossimpl-go`
# applies to core-go's publisher applies here, for the same reason — one stray
# line becomes a bogus env var and fails three layers away from the typo.
echo ">> bringing up the entity-workbench-go author"
bash "$HERE/go_author.sh" up > "$ENVFILE"
if grep -qvE '^[A-Z0-9_]+=' "$ENVFILE"; then
  echo "!! non-KEY=value line in $ENVFILE:"; cat "$ENVFILE"; exit 1
fi
# shellcheck disable=SC1090
set -a; . "$ENVFILE"; set +a
sed 's/^/   /' "$ENVFILE"

# --- dist, in the image ------------------------------------------------------
# `cors-serve.py` under `--network host`, exactly as `make serve` does it: the
# repo's rule is that no serve path goes through `python3 -m http.server`, and it
# is load-bearing the moment anything in a run fetches cross-origin.
podman rm -f "$CTR_DIST" >/dev/null 2>&1 || true
sleep 0.3
if ss -ltn "sport = :$DISTPORT" 2>/dev/null | grep -q LISTEN; then
  echo "!! :$DISTPORT is held by a process this rig did not start. The browser"
  echo "   would load ITS bytes and every assertion would be about a build"
  echo "   nobody here chose. Run in another slot: make <target> XI_SLOT=1"
  exit 1
fi
echo ">> dist on :$DISTPORT"
podman run -d --rm --name "$CTR_DIST" --security-opt label=disable --network host \
  -v "$PARENT:$CONTAINER_SRC_ROOT" \
  -w "$CONTAINER_SRC_ROOT/$(basename "$PWD")" \
  "$IMAGE" python3 tools/cors-serve.py dist "$DISTPORT" >/dev/null
for _ in $(seq 1 20); do
  curl -s -m 2 -o /dev/null "http://localhost:$DISTPORT/index.html" && break
  sleep 0.5
done
curl -s -m 2 -o /dev/null "http://localhost:$DISTPORT/index.html" || {
  echo "!! the dist server did not come up:"; podman logs "$CTR_DIST" 2>&1 | tail -5; exit 1; }

# --- one browser -------------------------------------------------------------
echo ">> Firefox grid on :$GRIDPORT"
podman rm -f "$CTR_FX" >/dev/null 2>&1 || true
# `--shm-size=2g`: podman's 64 MiB default destabilises the browser and the
# failure presents as a session that starts and then goes away mid-run — i.e. as
# a product defect. `tools/e2e/README.md` carries the long version.
podman run -d --rm --name "$CTR_FX" --shm-size=2g -p "$GRIDPORT":4444 "$FX_IMG" >/dev/null
for _ in $(seq 1 60); do
  curl -s -m 2 localhost:"$GRIDPORT"/status 2>/dev/null | grep -q '"ready": *true' && break
  sleep 1
done
curl -s -m 2 localhost:"$GRIDPORT"/status 2>/dev/null | grep -q '"ready": *true' || {
  echo "!! the grid never reported ready on :$GRIDPORT"; exit 1; }

# --- the rig's own control ---------------------------------------------------
# Assert the topology we think we built, from INSIDE the browser container,
# before the gate runs. Both legs, because they fail differently and both
# failures would be reported by the spike as something about the app:
#   dist unreachable       → "the reader never booted"
#   the author unreachable → "no live connection to the Go author"
# A WebSocket endpoint answers a plain GET with **426 Upgrade Required**; 000 is
# no route, and a 200 would mean something other than their peer is on that port.
echo ">> the rig's own control, from inside the browser container"
APP_CODE=$(podman exec "$CTR_FX" curl -s -m 5 -o /dev/null -w '%{http_code}' \
  "http://host.containers.internal:$DISTPORT/index.html" 2>/dev/null || true)
WS_CODE=$(podman exec "$CTR_FX" curl -s -m 5 -o /dev/null -w '%{http_code}' \
  "http://host.containers.internal:$XI_GO_PORT/ws" 2>/dev/null || true)
echo "   dist       → ${APP_CODE:-timeout} (want 200)"
echo "   their peer → ${WS_CODE:-timeout} (want 426 Upgrade Required)"
[ "$APP_CODE" = "200" ] || { echo "!! the browser cannot reach the app bytes"; exit 1; }
[ "$WS_CODE" = "426" ] || {
  echo "!! the browser cannot reach the Go author's WebSocket endpoint."
  echo "   426 is the only code that says 'a WebSocket listener is here'."
  exit 1; }

# --- the neuters -------------------------------------------------------------
# `XI_FALSIFY=no-listener` removes the author's container and nothing else, so the
# browser dials a port with nobody behind it. A gate that still passed would be
# serving those entries from somewhere other than the connection.
if [ "${XI_FALSIFY:-}" = "no-listener" ]; then
  echo ">> NEUTER no-listener: removing the author's container before the dial"
  bash "$HERE/go_author.sh" down
fi

# --- drive -------------------------------------------------------------------
echo ">> driving the gate"
set +e
XI_GRID="http://localhost:$GRIDPORT" \
XI_APP="http://host.containers.internal:$DISTPORT" \
XI_GO_WS="ws://host.containers.internal:$XI_GO_PORT/ws" \
XI_GO_PID="$XI_GO_PID" XI_GO_POSTS="$XI_GO_POSTS" XI_WB_REF="$XI_WB_REF" \
XI_PAIR="${XI_PAIR:-unknown}" XI_FALSIFY="${XI_FALSIFY:-}" \
XI_WB_CMDS="${XI_WB_CMDS:-}" XI_WB_CTR="${XI_WB_CTR:-}" \
  python3 "$HERE/$([ "${XI_MODE:-feed}" = folder ] && echo spike_folder_from_wb.py || echo spike_feed_from_go.py)"
RC=$?
set -e

# A neuter INVERTS the verdict: the run is correct when the gate fails. Reported
# in the rig rather than left to the reader, because a neuter that passed is the
# most expensive thing here to misread — it says the claim never depended on the
# precondition the neuter removed.
if [ -n "${XI_FALSIFY:-}" ]; then
  echo ""
  if [ "$RC" -ne 0 ]; then
    echo ">> NEUTER '$XI_FALSIFY': the gate FAILED, which is the PASS ✅"
    exit 0
  fi
  echo ">> NEUTER '$XI_FALSIFY': the gate PASSED — that is a FAILURE ❌ of the gate."
  echo "   The claim did not depend on the precondition this neuter removed, so"
  echo "   whatever the green run was measuring, it was not that."
  exit 1
fi

echo ""
echo ">> gate exit: $RC ($([ "$RC" -eq 0 ] && echo 'PASS ✅' || echo 'FAIL ❌'))"
echo "   the Go author's own log:  podman logs $(cat "$STATE/author.env" >/dev/null 2>&1; echo "xi-live-author$SFX")"
echo "   teardown:  bash $0 teardown"
exit "$RC"
