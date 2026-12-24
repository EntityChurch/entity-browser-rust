#!/bin/sh
# The `deps` step of `.entity/build.toml` (`B-381`), the one given the network: everything the build
# would otherwise download, into /out, so the `app` step compiles with none.
#   /in/src   this repository, the version being built
#   /in/core  entity-core-rust (its path dependencies are in our lockfiles)
#   /out/crates  every crate both lockfiles name (`cargo vendor`, checked against the lockfiles)
#   /out/trunk, /out/tauri  what trunk and Tauri's AppImage bundler fetch on their first build,
#                           from the URLs they use, checked against SHA256SUMS
# linuxdeploy and the AppImage runtime are published as moving `continuous` releases: when upstream
# moves one, the check below fails naming the file, and SHA256SUMS is moved on purpose.
set -eu
root=/src/entity-systems
echo "==> deps: copying the inputs (this repository, entity-core-rust)"
mkdir -p "$root"
cp -a /in/src "$root/entity-browser-rust"
cp -a /in/core "$root/entity-core-rust"
# The inputs are laid out read-only and the runner drops every capability: the copies are made ours (`build.sh`).
chmod -R u+w "$root"
cd "$root/entity-browser-rust"

echo "==> deps: downloading every crate the lockfiles name"
mkdir -p /out/crates
cargo vendor --locked --sync src-tauri/Cargo.toml /out/crates/vendor > /out/crates/cargo-config.toml

echo "==> deps: downloading the tools trunk and Tauri fetch"
get() { curl -fsSL --retry 3 -o "$1" "$2"; }

wb=0.2.117
mkdir -p "/out/trunk/wasm-bindgen-$wb" /out/tauri
get /tmp/wb.tar.gz "https://github.com/rustwasm/wasm-bindgen/releases/download/$wb/wasm-bindgen-$wb-x86_64-unknown-linux-musl.tar.gz"
tar --no-same-owner -xzf /tmp/wb.tar.gz -C /tmp
cp "/tmp/wasm-bindgen-$wb-x86_64-unknown-linux-musl/wasm-bindgen" "/out/trunk/wasm-bindgen-$wb/wasm-bindgen"

t=/out/tauri
get $t/linuxdeploy-x86_64.AppImage https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy/linuxdeploy-x86_64.AppImage
get $t/AppRun-x86_64 https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
get $t/linuxdeploy-plugin-gtk.sh https://raw.githubusercontent.com/tauri-apps/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh
get $t/linuxdeploy-plugin-gstreamer.sh https://raw.githubusercontent.com/tauri-apps/linuxdeploy-plugin-gstreamer/master/linuxdeploy-plugin-gstreamer.sh
get $t/linuxdeploy-plugin-appimage.AppImage https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/continuous/linuxdeploy-plugin-appimage-x86_64.AppImage
get $t/runtime-x86_64 https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64
# As Tauri's bundler does after its own download: zero linuxdeploy's AppImage magic (offset 8, `AI\x02`)
# so it runs with no FUSE. Its pinned sum is of the file so edited.
printf '\000\000\000' | dd of=$t/linuxdeploy-x86_64.AppImage bs=1 seek=8 count=3 conv=notrunc 2>/dev/null

echo "==> deps: checking each tool against SHA256SUMS"
cd /out
sha256sum -c "$root/entity-browser-rust/tools/build-on-b/SHA256SUMS"
chmod 0755 trunk/*/wasm-bindgen tauri/*
du -sh /out/crates /out/trunk /out/tauri
