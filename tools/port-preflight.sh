#!/usr/bin/env bash
# Refuse to build or launch the desktop while something else holds a port it
# must own. Runs on the HOST, before the build, because the desktop runs with
# --net=host and its app server refuses a taken port rather than moving
# (app_server::start, 2026-09-07).
#
# Earned twice. 2026-09-07 and again 2026-11-11: a leftover
# `cors-serve.py dist-site 8081` container from six days earlier answered every
# visitor at :8081 with an old build — no apps, no folder sync — while the
# desktop's own refusal went to one row of System Overview, after a
# multi-minute build. A refusal nobody sees is a silence; this one exits
# non-zero before any time is spent, and names who holds the port.
#
# usage: tools/port-preflight.sh <port> [<port> ...]   (the app server's, the peer listener's)
set -u
fail=0
for port in "$@"; do
  [ "$port" = 0 ] && continue  # 0 = any free port; nothing to check
  if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
    fail=1
    echo "!! port $port is already in use — the desktop needs it and will not start." >&2
    echo "   (8081 = the app other devices open; 4041 = the peer listener they connect to.)" >&2
    if command -v ss >/dev/null 2>&1; then
      ss -ltnpH "sport = :$port" 2>/dev/null | sed 's/^/   held by: /' >&2
    fi
    if command -v podman >/dev/null 2>&1; then
      # A rootless container's listener shows up as a bare process; name the container too.
      podman ps --no-trunc --format '{{.Names}}  {{.Command}}' 2>/dev/null \
        | grep -E "(^|[ :])$port( |$)" | sed 's/^/   container: /' >&2
    fi
    echo "   Stop it (e.g. 'podman stop <container>' or kill the pid above) and re-run." >&2
  fi
done
exit $fail
