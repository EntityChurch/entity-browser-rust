#!/bin/sh
# Serve a dist on localhost and run a memory probe against it, IN THE IMAGE (`make memory-probe`).
#
#   run.sh <dist> <port> <url-query> [memory_probe.py args...]
#
# localhost, not host.containers.internal: only a secure context reaches the Worker arm (OPFS),
# and the probe asserts the arm it got. The file server is a child of this container's shell, so
# it ends with the container (`podman run --rm`) — nothing here has to stop it.
set -u
dist=$1; port=$2; query=$3; shift 3
python3 tools/cors-serve.py "$dist" "$port" >/tmp/memory-probe-serve.log 2>&1 &
i=0
# Not "something answers": the bytes it serves are THIS dist's index.html. A port already taken makes
# our bind fail quietly, and the probe would then measure whatever the other server is serving.
until python3 -c "import urllib.request,sys; sys.exit(urllib.request.urlopen('http://localhost:$port/index.html', timeout=1).read() != open('$dist/index.html','rb').read())" 2>/dev/null; do
    i=$((i + 1))
    if [ $i -gt 50 ]; then
        echo "memory-probe: :$port is not serving $dist within 10 s (taken by another server?)"; cat /tmp/memory-probe-serve.log; exit 2
    fi
    sleep 0.2
done
python3 tools/e2e/memory-probe/memory_probe.py "http://localhost:$port/$query" "$@"
