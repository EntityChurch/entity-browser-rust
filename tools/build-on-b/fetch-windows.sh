#!/bin/sh
# The `deps-windows` step of `.entity/build.toml` (`B-480`), the Windows chain's one step given the network:
# everything the `windows` step would otherwise download, into /out, so it cross-compiles with none. Its own
# step, never Linux's `deps`: a Windows toolchain failure never stops the Linux build, nor the other way.
#   /in/src   this repository, the version being built
#   /in/core  entity-core-rust (its path dependencies are in our lockfiles)
#   /out/crates  every crate both lockfiles name (`cargo vendor`, checked against the lockfiles)
#   /out/trunk   the wasm-bindgen trunk fetches, checked against SHA256SUMS-windows
#   /out/tauri   the NSIS plugin Tauri's bundler fetches, checked against SHA256SUMS-windows
#   /out/xwin    Microsoft's CRT and Windows SDK (cargo-xwin's cache), at pinned versions, checked
#                against the one digest SHA256SUMS-windows names for the whole unpacked tree
set -eu
root=/src/entity-systems
here=/in/src/tools/build-on-b
echo "==> deps-windows: copying the inputs (this repository, entity-core-rust)"
mkdir -p "$root"
cp -a /in/src "$root/entity-browser-rust"
cp -a /in/core "$root/entity-core-rust"
chmod -R u+w "$root"
cd "$root/entity-browser-rust"

echo "==> deps-windows: downloading every crate the lockfiles name"
mkdir -p /out/crates
cargo vendor --locked --sync src-tauri/Cargo.toml /out/crates/vendor > /out/crates/cargo-config.toml

get() { curl -fsSL --retry 3 -o "$1" "$2"; }

echo "==> deps-windows: downloading the tools trunk and Tauri's NSIS bundler fetch"
wb=0.2.117
mkdir -p "/out/trunk/wasm-bindgen-$wb"
get /tmp/wb.tar.gz "https://github.com/rustwasm/wasm-bindgen/releases/download/$wb/wasm-bindgen-$wb-x86_64-unknown-linux-musl.tar.gz"
tar --no-same-owner -xzf /tmp/wb.tar.gz -C /tmp
cp "/tmp/wasm-bindgen-$wb-x86_64-unknown-linux-musl/wasm-bindgen" "/out/trunk/wasm-bindgen-$wb/wasm-bindgen"
# Tauri's NSIS bundler fetches this plugin on its first Windows build and checks it against the SHA-1
# tauri-cli 2.12.6 pins (75197fee…); SHA256SUMS-windows pins the same file.
t=/out/tauri/NSIS/Plugins/x86-unicode/additional
mkdir -p $t
get $t/nsis_tauri_utils.dll https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll

# Microsoft's CRT and Windows SDK, under Microsoft's licence, which the operator accepts for this build
# (meta `-23-o` MB-23o-1, as `XWIN_ACCEPT_LICENSE=1` for `make dist DIST_OS=windows`). Pinned by version, so a
# newer SDK in Microsoft's manifest is never taken; and the unpacked tree is checked against one digest, so a
# version Microsoft re-published with other bytes fails here naming it. Measured 12-23: two downloads, one
# digest, 5,624 files. Moving a version moves the digest in SHA256SUMS-windows, on purpose.
xwin_vs=17 xwin_sdk=10.0.26100 xwin_crt=14.44.17.14
echo "==> deps-windows: downloading Microsoft's CRT $xwin_crt and Windows SDK $xwin_sdk (VS $xwin_vs, x86_64)"
XWIN_ACCEPT_LICENSE=1 XWIN_CACHE_DIR=/out/xwin XWIN_ARCH=x86_64 cargo xwin cache xwin \
  --xwin-version "$xwin_vs" --xwin-sdk-version "$xwin_sdk" --xwin-crt-version "$xwin_crt"

echo "==> deps-windows: checking each tool against SHA256SUMS-windows"
cd /out
grep -v '  xwin/$' "$here/SHA256SUMS-windows" | sha256sum -c -
want=$(grep '  xwin/$' "$here/SHA256SUMS-windows" | cut -d' ' -f1)
got=$(cd /out/xwin/xwin && find . -type f ! -name DONE | LC_ALL=C sort | xargs -d '\n' sha256sum | sha256sum | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "deps-windows: the CRT and SDK unpacked to $got, not the pinned $want (SHA256SUMS-windows)" >&2
  exit 1
fi
echo "xwin/: OK ($got)"
chmod 0755 trunk/*/wasm-bindgen
du -sh /out/crates /out/trunk /out/tauri /out/xwin
