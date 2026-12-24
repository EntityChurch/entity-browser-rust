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
#   ⭐ `FRESH_STORE=1` points it at an EMPTY store under OUT instead: a machine that never ran `make image`
#   and holds no image, so B must pull its probe's runner and build each step's image (`B-406`). ⚠ That
#   store is OUT's, gigabytes once built: `podman --storage-opt …` cannot remove it, `rm -rf` after
#   `podman unshare` can (`podman unshare rm -rf OUT/containers`).
# - `SRC=<dir>`: what B versions as this repository (default: this checkout). A fresh `git clone` is what
#   a person on another machine has.
# - `TAURI_WEBVIEW_AUTOMATION=true` + `WebKitWebDriver` with `browserName: wry`: WebDriver into wry.
# - ONE launch: B serves builds with nothing configured (`B-406`), and probes on the build's own image.
#   `WORKLOAD_RUNNER=<repo>@sha256:<digest>` restores the old path — a first launch (`boot`) so B makes
#   its own folder (one written ahead of it is left alone), then the probe image added to its config.
set -eu
PHASE=$1
BIN=$(readlink -f "$2")
OUT=$(mkdir -p "$3" && cd "$3" && pwd)
BOUND=${4:-2400}
HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../../.." && pwd)
PIN=$(cat "$REPO/tools/core-rust.pin")
CORE=${CORE_DIR:-$HOME/.cache/entity-browser-core-pin/$PIN}
RUNNER=${WORKLOAD_RUNNER:-}
# The `save` repository's image, pulled by its digest when podman does not hold it (`[image] pull`).
SAVE_IMAGE=docker.io/library/alpine@sha256:5291449c3df73caf6ed85e649dec1b9e818b39a5d8c871e97afc13e9cd5e8fa8
WD_PORT=${WD_PORT:-4490}
APP_PORT=${APP_PORT:-8590}
PEER_PORT=${PEER_PORT:-4590}
SOCK=wayland-desktop-press-$$

[ -d "$CORE" ] || { echo "desktop-press: no core-rust export at $CORE (run any make verb once)"; exit 2; }
# ⛔ A port already listening is another press's: its WebKitWebDriver outlives its desktop (bounded, not ended),
# and the wait below for "the port listens" passed at once and drove THAT desktop, its data and its runs
# (12-18 (a): a second press measured the first one's build). Refused, naming the knob.
for p in "$WD_PORT" "$APP_PORT" "$PEER_PORT"; do
  if ss -ltn | grep -q "[:.]$p "; then
    echo "desktop-press: port $p is already listening (another press, bounded by its own timeout); pick free ones: WD_PORT= APP_PORT= PEER_PORT="
    exit 2
  fi
done
mkdir -p "$OUT/repos" "$OUT/entity" "$OUT/xdg-data" "$OUT/xdg-cache" "$OUT/shim" "$OUT/logs"
SRC=$(cd "${SRC:-$REPO}" && pwd)
ln -sfn "$SRC" "$OUT/repos/entity-browser-rust"
# `save` (12-17 (e)): a repository whose build takes seconds on the runner image B already holds, making one
# text file and one program, so the Builds window's Show and Save can be pressed on each.
if [ "$PHASE" = save ]; then
  mkdir -p "$OUT/repos/press-save/.entity"
  printf 'what the save press builds\n' > "$OUT/repos/press-save/README"
  cat > "$OUT/repos/press-save/.entity/build.toml" <<EOF
command = ["sh", "-c", "echo hello from the save press > /out/hello.txt && cp /bin/busybox /out/prog && chmod 0755 /out/prog"]

[environment.container]
oci = "${SAVE_IMAGE#*@}"

[image]
pull = "${SAVE_IMAGE%@*}"

[mounts.src]
dir = "in"
at = "/in/src"

[mounts.out]
dir = "out"
at = "/out"
EOF
fi
ln -sfn "$CORE" "$OUT/repos/entity-core-rust"
if [ "${FRESH_STORE:-}" = 1 ]; then
  mkdir -p "$OUT/containers/storage" "$OUT/containers/run"
  graph="$OUT/containers/storage" run="$OUT/containers/run"
  echo "desktop-press: FRESH_STORE — podman starts empty at $graph"
else
  graph=$(podman info --format '{{.Store.GraphRoot}}') run=$(podman info --format '{{.Store.RunRoot}}')
fi
cat > "$OUT/storage.conf" <<EOF
[storage]
driver = "overlay"
graphroot = "$graph"
runroot = "$run"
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
if [ -n "$RUNNER" ]; then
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
fi
echo "desktop-press: $PHASE — B builds on rootless podman${RUNNER:+, probe image $RUNNER}; its log is $OUT/logs/desktop.log, screenshots $OUT/shots/"
drive "$PHASE"
