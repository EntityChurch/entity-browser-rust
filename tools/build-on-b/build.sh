#!/bin/sh
# The `app` step of `.entity/build.toml` (`B-381`): this repository's Linux desktop as an AppImage,
# with no network. The run hands three read-only inputs; they are copied to the paths every container
# build of ours uses, because cargo hashes an outside path dependency's absolute path into what it
# builds (entity-apps' builds §8x):
#   /in/src   this repository, the version being built
#   /in/core  entity-core-rust
#   /in/deps  the `deps` step's output (`fetch.sh`): the crates, and the tools trunk and Tauri fetch
# The AppImage is written to /out.
set -eu
root=/src/entity-systems
echo "==> app: copying the inputs (this repository, entity-core-rust, what deps downloaded)"
mkdir -p "$root" "$HOME/.cache"
cp -a /in/src "$root/entity-browser-rust"
cp -a /in/core "$root/entity-core-rust"
cp -a /in/deps/trunk "$HOME/.cache/trunk"
cp -a /in/deps/tauri "$HOME/.cache/tauri"
# A run's inputs are laid out read-only (folders 0555, files 0444) and the runner drops every capability,
# so root here cannot write where the mode says no: `cp -a` keeps those modes, and the build's own
# `dist/` was refused (operator, 12-16 (i)). The copies are ours to build in.
chmod -R u+w "$root" "$HOME/.cache/trunk" "$HOME/.cache/tauri"
export TRUNK_SKIP_VERSION_CHECK=true LDAI_RUNTIME_FILE="$HOME/.cache/tauri/runtime-x86_64"
cat > "${CARGO_HOME:-/usr/local/cargo}/config.toml" <<CONF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/in/deps/crates/vendor"

[net]
offline = true
CONF
cd "$root/entity-browser-rust"
echo "==> app: building the AppImage with no network (several minutes)"
echo "    The lines below saying 'LIVE entity-core-rust checkout' and 'could not be read as a git checkout'"
echo "    are expected here: a run is handed versions, not git checkouts, and the run's record says which."
# No `.git` reaches a run, so the build stamp says `unknown` for both commits, which is true here: what
# this was built from is the run's record (each input by bundle name, and `built_from` reads them back
# as repository versions and the step that made them). `ALLOW_DIRTY=1` lets the release guard accept that.
make dist NATIVE=1 DIST_BUNDLES=appimage ALLOW_DIRTY=1
echo "==> app: done; the AppImage is the run's output"
find artifacts -name '*.AppImage' -exec cp {} /out/ \;
ls -l /out
