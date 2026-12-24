#!/bin/sh
# The `windows` step of `.entity/build.toml` (meta `-23-o` MB-23o-1): this repository's Windows desktop as
# an NSIS installer, cross-built from Linux with no network, as `make dist DIST_OS=windows` builds it
# (cargo-xwin, `STATIC_VCRUNTIME=true`, the NSIS 3.11 header; `B-451`). Laid out as `build.sh` lays out
# the `app` step, for the same reasons:
#   /in/src   this repository, the version being built
#   /in/core  entity-core-rust
#   /in/deps  the `deps-windows` step's output (`fetch-windows.sh`): the crates, the tools trunk and
#             Tauri's NSIS bundler fetch, and Microsoft's CRT and Windows SDK (`xwin`), each checked
# The installer is written to /out as `entity-browser_<version>_windows_x64_setup.exe`. Nothing here is
# Linux's: a failure on one platform never stops the other (BUILD-FILE 17.3).
set -eu
root=/src/entity-systems
echo "==> windows: copying the inputs (this repository, entity-core-rust, what deps downloaded)"
mkdir -p "$root" "$HOME/.cache"
cp -a /in/src "$root/entity-browser-rust"
cp -a /in/core "$root/entity-core-rust"
cp -a /in/deps/trunk "$HOME/.cache/trunk"
cp -a /in/deps/tauri "$HOME/.cache/tauri"
# cargo-xwin writes beside the SDK on first use (its `clang-cl` link, a cmake toolchain file).
cp -a /in/deps/xwin "$HOME/.cache/cargo-xwin"
chmod -R u+w "$root" "$HOME/.cache/trunk" "$HOME/.cache/tauri" "$HOME/.cache/cargo-xwin"
# XWIN_ARCH as `fetch-windows.sh` downloaded it: the cache holds x86_64 only.
export TRUNK_SKIP_VERSION_CHECK=true XWIN_CACHE_DIR="$HOME/.cache/cargo-xwin" XWIN_ARCH=x86_64
cat > "${CARGO_HOME:-/usr/local/cargo}/config.toml" <<CONF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/in/deps/crates/vendor"

[net]
offline = true
CONF
cd "$root/entity-browser-rust"
echo "==> windows: cross-building the installer with no network (several minutes)"
echo "    The lines below saying 'LIVE entity-core-rust checkout' and 'could not be read as a git checkout'"
echo "    are expected here, as in the \`app\` step: a run is handed versions, not git checkouts."
# The licence was accepted where the SDK was downloaded (`fetch-windows.sh`); the Makefile asks for it again.
make dist NATIVE=1 DIST_OS=windows XWIN_ACCEPT_LICENSE=1 ALLOW_DIRTY=1
echo "==> windows: done; the installer is the run's output"
find artifacts -name '*_setup.exe' -exec cp {} /out/ \;
ls -l /out
