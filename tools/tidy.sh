#!/bin/sh
# make tidy — list the run leftovers on this box, and remove them only when asked.
#
#   tools/tidy.sh          DRY RUN: print every item, one per line, and change nothing
#   tools/tidy.sh --yes    remove exactly the items the dry run prints
#
# Three kinds, each bounded so a thing in use is never on the list:
#   container  running OUR build image ($IMAGE) and serving (cors-serve / http.server),
#              started more than $MIN_AGE_H hours ago. Other images — another seat's
#              Selenium, unrelated apps — are never listed, whatever their age.
#   server     a host `python3 -m http.server` / `cors-serve.py` older than $MIN_AGE_H
#              hours, not inside a container. Listed with what it serves, so you can see
#              whose it is.
#   dir        a top-level `dist-*` directory in this repo that git ignores and nothing
#              has written to for $MIN_AGE_H hours. `dist/` itself is never listed.
#
# Earned 2026-11-12 (B-132): 249 stale host servers, 6 serve containers up to 8 weeks
# old (one holding a port a review rig wanted), 25 dist-* dirs from hand runs.
set -u
YES=0; [ "${1:-}" = "--yes" ] && YES=1
IMAGE="${IMAGE:-entity-browser-rust-build}"
MIN_AGE_H="${MIN_AGE_H:-24}"
min_age_s=$((MIN_AGE_H * 3600))
now=$(date +%s)
repo="$(cd "$(dirname "$0")/.." && pwd)"

age() { s=$1; if [ "$s" -ge 86400 ]; then echo "$((s / 86400))d"; else echo "$((s / 3600))h"; fi; }
act() { # kind, age-seconds, label, command...
  kind=$1; a=$2; label=$3; shift 3
  printf '  %-9s %5s  %s\n' "$kind" "$(age "$a")" "$label"
  [ "$YES" = 1 ] && { "$@" >/dev/null 2>&1 || echo "    ↳ failed: $*" >&2; }
}

echo "== containers (image $IMAGE, serving, older than ${MIN_AGE_H}h)"
if command -v podman >/dev/null 2>&1; then
  podman ps --filter "ancestor=$IMAGE" --format '{{.ID}} {{.Names}}' | while read -r id name; do
    cmd="$(podman inspect --format '{{join .Config.Cmd " "}}' "$id" 2>/dev/null)"
    case "$cmd" in *cors-serve*|*http.server*) ;; *) continue ;; esac
    created="$(podman inspect --format '{{.Created.Unix}}' "$id" 2>/dev/null)" || continue
    a=$((now - created)); [ "$a" -ge "$min_age_s" ] || continue
    wd="$(podman inspect --format '{{.Config.WorkingDir}}' "$id" 2>/dev/null)"
    act container "$a" "$name  from $(basename "$wd"): $(echo "$cmd" | cut -c1-80)" podman rm -f "$id"
  done
fi

echo "== host servers (python3 http.server / cors-serve.py, older than ${MIN_AGE_H}h)"
ps -eo pid=,etimes=,args= | while read -r pid secs args; do
  case "$args" in python3*http.server*|python3*cors-serve.py*) ;; *) continue ;; esac
  [ "$secs" -ge "$min_age_s" ] || continue
  # A process inside a container is that container's; removing the container stops it.
  grep -qs libpod "/proc/$pid/cgroup" && continue
  act server "$secs" "pid $pid  $(echo "$args" | sed "s#$HOME#~#g" | cut -c1-110)" kill "$pid"
done

echo "== dirs (dist-* in this repo, git-ignored, untouched for ${MIN_AGE_H}h)"
for d in "$repo"/dist-*; do
  [ -d "$d" ] || continue
  git -C "$repo" check-ignore -q "$d" || continue
  newest="$(find "$d" -printf '%T@\n' 2>/dev/null | sort -n | tail -1 | cut -d. -f1)"
  a=$((now - ${newest:-0})); [ "$a" -ge "$min_age_s" ] || continue
  act dir "$a" "$(basename "$d")  ($(du -sh "$d" 2>/dev/null | cut -f1))" rm -rf -- "$d"
done

if [ "$YES" = 1 ]; then echo "tidy: removed the items above."
else echo "tidy: DRY RUN, nothing changed. \`make tidy YES=1\` removes exactly the items above."
fi
