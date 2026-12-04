#!/usr/bin/env bash
# rig.sh — the host half of `make crossimpl-files` (`A-23b-3`).
#
#   bash tools/crossimpl/files-host/rig.sh up     # build their host, start it, wait on the port
#   bash tools/crossimpl/files-host/rig.sh down   # print its log, remove the container
#
# `XI_FILES_FALSIFY=1` makes the host grant BOTH folders; the reader must then go
# red. `make crossimpl-files XI_FILES_FALSIFY=1` is the falsification.
#
# The host is `main.go` beside this file, built static from entity-workbench-go's
# tree in place (`go.work`) and run in our build image with host networking, the
# same shape as `tools/e2e/crossimpl-live/go_author.sh`. The reader is our
# `crossimpl_files` test, which the Makefile runs in between. They meet in
# `target/crossimpl-files/` (`reader.pid` → `host.env` → `done`), and the host
# exits by itself on `done`, so nothing here ever signals a process.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
IMAGE="${XI_IMAGE:-entity-browser-rust-build}"
PORT="${XI_FILES_PORT:-9321}"
CTR="xi-files-host"
STATE="$PWD/target/crossimpl-files"
WB="${WB_REPO:-../entity-workbench-go}"
GO="${GO_REPO:-../entity-core-go}"

say() { echo "$@" >&2; }

tip() { # the commit a sibling is at, and whether its checkout is dirty
  local d="$1" n
  [ -d "$d/.git" ] || { echo "absent"; return; }
  n=$(git -C "$d" status --porcelain | wc -l)
  echo "$(git -C "$d" rev-parse --short HEAD)$( [ "$n" -gt 0 ] && echo " (+$n dirty)")"
}

case "${1:-}" in
up)
  command -v go >/dev/null || { say "!! no go on this host: the host half is built from their tree with it"; exit 1; }
  [ -d "$WB/workbench" ] || { say "!! no entity-workbench-go at $WB — this rig consumes their host and has no fallback"; exit 1; }
  podman image exists "$IMAGE" || { say "!! image $IMAGE missing — run \`make image\`"; exit 1; }
  if ss -ltn "sport = :$PORT" 2>/dev/null | grep -q LISTEN; then
    say "!! :$PORT is held by a process this rig did not start. Refusing; set XI_FILES_PORT."
    exit 1
  fi
  podman rm -f "$CTR" >/dev/null 2>&1 || true
  mkdir -p "$STATE"
  rm -f "$STATE/reader.pid" "$STATE/host.env" "$STATE/host.env.tmp" "$STATE/done" "$STATE/host.log"

  say ">> pair: entity-workbench-go $(tip "$WB") · entity-core-go $(tip "$GO") · ours $(tip .)"
  ( cd "$HERE" && CGO_ENABLED=0 go build -o "$STATE/files-host" . ) || {
    say "!! the host did not build against their tree — a finding about the PAIR, report the compiler output as-is"
    exit 1
  }
  podman run -d --name "$CTR" --security-opt label=disable --network host \
    -v "$STATE:/state" "$IMAGE" /state/files-host \
    -listen "ws://127.0.0.1:$PORT/ws" -state /state ${XI_FILES_FALSIFY:+-falsify} >/dev/null
  for _ in $(seq 1 80); do
    if ss -ltn "sport = :$PORT" 2>/dev/null | grep -q LISTEN; then
      say ">> their files host is listening on :$PORT"
      exit 0
    fi
    sleep 0.25
  done
  say "!! their host did not bind :$PORT within 20s. Its log:"
  podman logs "$CTR" 2>&1 | sed 's/^/     /' >&2 || true
  exit 1
  ;;
down)
  podman logs "$CTR" > "$STATE/host.log" 2>&1 || true
  [ -s "$STATE/host.log" ] && sed 's/^/   host| /' "$STATE/host.log" >&2
  podman rm -f "$CTR" >/dev/null 2>&1 || true
  ;;
*)
  say "usage: rig.sh up|down"; exit 2 ;;
esac
