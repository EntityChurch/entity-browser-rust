#!/bin/sh
# `make desktop-press` — the REAL desktop (Tauri + B), driven headless as a person drives it (`B-381`,
# 12-16 (j)): `drive.py` opens Repositories on B and either measures its layout (`layout`) or presses
# **Build** on this repository and follows the build in the Builds window to its end (`build`).
#
#   tools/e2e/desktop-press/run.sh PHASE BIN OUT [BOUND_S]
#
# Everything here is BOUNDED by `timeout`, the display and the driver included: the desktop outlives its
# window, and an agent seat on this host may not end a process, so nothing started here may need ending.
#
# What each piece is for, each found the hard way:
# - `kwin_wayland --virtual`: a display of its own, nothing drawn on the person's screen.
# - `dbus-run-session`: the desktop is single-instance over the SESSION bus; on the real bus a launch
#   hands itself to the running desktop (raising its window) and exits 0 in 90 ms.
# - `shim/podman`: B's runner asks the user's systemd for each container's cgroup, which is on the REAL
#   bus; on the private one every run fails `crun: sd-bus call … Input/output error`.
# - `CONTAINERS_STORAGE_CONF`: the WebView's `XDG_DATA_HOME` is moved, which would move podman's
#   images too; this points podman back at the host's store, where the build image is.
# - `TAURI_WEBVIEW_AUTOMATION=true` + `WebKitWebDriver` with `browserName: wry`: WebDriver into wry.
# - TWO launches on a fresh OUT: a B serves builds only when its `config.toml` names a runner, and B makes
#   its own peer folder (one written ahead of it is left alone, and B takes `system-backend-2`). The
#   first launch (`boot`) lets it; the runner is added to the folder B made, and B reads it at start.
set -eu
PHASE=$1
BIN=$(readlink -f "$2")
OUT=$(mkdir -p "$3" && cd "$3" && pwd)
BOUND=${4:-2400}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../../.." && pwd)
PIN=$(cat "$REPO/tools/core-rust.pin")
CORE=${CORE_DIR:-$HOME/.cache/entity-browser-core-pin/$PIN}
RUNNER=${WORKLOAD_RUNNER:-docker.io/library/alpine@sha256:5291449c3df73caf6ed85e649dec1b9e818b39a5d8c871e97afc13e9cd5e8fa8}
WD_PORT=${WD_PORT:-4490}
APP_PORT=${APP_PORT:-8590}
PEER_PORT=${PEER_PORT:-4590}
SOCK=wayland-desktop-press-$$

[ -d "$CORE" ] || { echo "desktop-press: no core-rust export at $CORE (run any make verb once)"; exit 2; }
mkdir -p "$OUT/repos" "$OUT/entity" "$OUT/xdg-data" "$OUT/xdg-cache" "$OUT/shim" "$OUT/logs"
ln -sfn "$REPO" "$OUT/repos/entity-browser-rust"
# `save` (12-17 (e)): a repository whose build takes seconds on the runner image B already holds, making one
# text file and one program, so the Builds window's Show and Save can be pressed on each.
if [ "$PHASE" = save ]; then
  mkdir -p "$OUT/repos/press-save/.entity"
  printf 'what the save press builds\n' > "$OUT/repos/press-save/README"
  cat > "$OUT/repos/press-save/.entity/build.toml" <<EOF
command = ["sh", "-c", "echo hello from the save press > /out/hello.txt && cp /bin/busybox /out/prog && chmod 0755 /out/prog"]

[environment.container]
oci = "${RUNNER#*@}"

[mounts.src]
dir = "in"
at = "/in/src"

[mounts.out]
dir = "out"
at = "/out"
EOF
fi
ln -sfn "$CORE" "$OUT/repos/entity-core-rust"
cat > "$OUT/storage.conf" <<EOF
[storage]
driver = "overlay"
graphroot = "$(podman info --format '{{.Store.GraphRoot}}')"
runroot = "$(podman info --format '{{.Store.RunRoot}}')"
EOF
cat > "$OUT/shim/podman" <<EOF
#!/bin/sh
DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus exec $(command -v podman) "\$@"
EOF
cat > "$OUT/app.sh" <<EOF
#!/bin/sh
export PATH="$OUT/shim:\$PATH"
exec timeout $BOUND "$BIN" "\$@"
EOF
chmod +x "$OUT/shim/podman" "$OUT/app.sh"

timeout "$BOUND" kwin_wayland --virtual --socket "$SOCK" --width 1600 --height 1000 > "$OUT/logs/kwin.log" 2>&1 &
for _ in $(seq 1 50); do [ -S "$XDG_RUNTIME_DIR/$SOCK" ] && break; sleep 0.2; done
timeout "$BOUND" dbus-run-session -- env -u DISPLAY \
  WAYLAND_DISPLAY="$SOCK" GDK_BACKEND=wayland TAURI_WEBVIEW_AUTOMATION=true WEBKIT_DISABLE_DMABUF_RENDERER=1 \
  ENTITY_DATA_DIR="$OUT/entity" ENTITY_BROWSER_APP_PORT="$APP_PORT" ENTITY_BROWSER_PEER_PORT="$PEER_PORT" \
  ENTITY_BROWSER_LOOPBACK_ONLY=1 ENTITY_BROWSER_REPOS="$OUT/repos" \
  XDG_DATA_HOME="$OUT/xdg-data" XDG_CACHE_HOME="$OUT/xdg-cache" CONTAINERS_STORAGE_CONF="$OUT/storage.conf" \
  RUST_LOG=info WebKitWebDriver --port="$WD_PORT" > "$OUT/logs/desktop.log" 2>&1 &
for _ in $(seq 1 50); do ss -ltn | grep -q "127.0.0.1:$WD_PORT " && break; sleep 0.2; done

drive() { OUT="$OUT" WD_PORT="$WD_PORT" APP_PORT="$APP_PORT" PEER_PORT="$PEER_PORT" GRID="${GRID:-}" timeout "$BOUND" python3 "$HERE/drive.py" "$1" "$OUT/app.sh"; }
# The folder B made for itself: the one the desktop manages.
b_config() { grep -l '^managed_by = "tauri"' "$OUT"/entity/peers/*/config.toml 2>/dev/null | head -1; }
if [ -z "$(b_config)" ]; then
  echo "desktop-press: first launch, so B makes its folder"
  drive boot
  sleep 3
fi
cfg=$(b_config)
[ -n "$cfg" ] || { echo "desktop-press: B made no peer folder under $OUT/entity/peers"; exit 2; }
grep -q '^workload_runner' "$cfg" || echo "workload_runner = \"$RUNNER\"" >> "$cfg"
echo "desktop-press: $PHASE — B ($cfg) builds on $RUNNER; its log is $OUT/logs/desktop.log, screenshots $OUT/shots/"
drive "$PHASE"
