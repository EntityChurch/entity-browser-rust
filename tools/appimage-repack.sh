#!/bin/sh
# appimage-repack.sh — take the Wayland client libraries back out of Tauri's AppImage.
#
#   usage: appimage-repack.sh <bundle-root> <version>
#
# linuxdeploy copies every library WebKitGTK links into the AppDir, `libwayland-*` included. Those
# are the host's to supply: the graphics driver (mesa's libEGL) is NOT bundled, so a bundled
# libwayland meets the host's libEGL, and on a host whose two disagree WebKit's page process aborts
# at its first EGL call — `Could not create default EGL display: EGL_BAD_PARAMETER. Aborting...` —
# and the window is blank while the tray and B run (operator, 2026-12-17, on the AppImage B built;
# Fedora 43). Measured on that artifact: `WEBKIT_DISABLE_DMABUF_RENDERER=1` does not help; the same
# AppDir with `libwayland-*` removed renders. Every host with GTK 3 has libwayland, since GTK links it.
#
# Tauri exposes no way to pass linuxdeploy `--exclude-library`, so this runs after the bundler: it
# removes the libraries from the AppDir the bundler leaves beside the AppImage and repacks it with
# the same appimage plugin and runtime the bundler used (Tauri's cache; `LDAI_RUNTIME_FILE` when the
# build has no network, as on B). The AppImage keeps its name, so `dist-stage.sh` stages it as before.
set -eu

if [ $# -ne 2 ]; then
    echo "usage: $0 <bundle-root> <version>" >&2
    exit 2
fi
dir="$1/appimage"
version=$2
[ -d "$dir" ] || exit 0 # no AppImage was asked for

# The AppImage this build wrote is the one carrying this version: an older one can sit beside it.
image=$(find "$dir" -maxdepth 1 -type f -name "*_${version}_*.AppImage" | head -n 2)
appdir=$(find "$dir" -maxdepth 1 -type d -name "*.AppDir" | head -n 2)
if [ -z "$image" ] || [ "$(printf '%s\n' "$image" | wc -l)" -ne 1 ] \
    || [ -z "$appdir" ] || [ "$(printf '%s\n' "$appdir" | wc -l)" -ne 1 ]; then
    echo "appimage-repack: expected one ${version} AppImage and one AppDir in '$dir'; found:" >&2
    ls -la "$dir" >&2
    exit 1
fi

tools="${XDG_CACHE_HOME:-$HOME/.cache}/tauri"
plugin="$tools/linuxdeploy-plugin-appimage.AppImage"
if [ ! -x "$plugin" ]; then
    echo "appimage-repack: the appimage plugin Tauri's bundler used is not at '$plugin'" >&2
    exit 1
fi
if [ -z "${LDAI_RUNTIME_FILE:-}" ] && [ -f "$tools/runtime-x86_64" ]; then
    export LDAI_RUNTIME_FILE="$tools/runtime-x86_64"
fi

removed=$(find "$appdir/usr/lib" -maxdepth 1 -name 'libwayland-*' -print)
if [ -z "$removed" ]; then
    echo "appimage-repack: no libwayland-* in $(basename "$appdir"); leaving $(basename "$image") as built"
    exit 0
fi
echo "==> appimage-repack: the host supplies these, not the AppImage:"
printf '%s\n' "$removed" | sed 's|.*/|      |'
printf '%s\n' "$removed" | while IFS= read -r f; do rm -f "$f"; done

out="$image.repack"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 LDAI_OUTPUT="$out" "$plugin" --appdir "$appdir" >"$dir/repack.log" 2>&1 || {
    echo "appimage-repack: the appimage plugin failed; its log:" >&2
    cat "$dir/repack.log" >&2
    exit 1
}
mv -f "$out" "$image"
echo "    repacked $(basename "$image") ($(du -h "$image" | cut -f1))"
