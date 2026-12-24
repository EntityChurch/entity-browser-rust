#!/bin/sh
# Both lockfiles hold what the manifests ask, checked as the release reads them (`--locked`).
#
# WHY THIS EXISTS (12-23 (h)). The release build's `deps` step runs `cargo vendor --locked --sync
# src-tauri/Cargo.toml` (`tools/build-on-b/fetch.sh`). Core-rust `071ad324` gave `entity-sdk-workload` two
# dependencies, `make core-bump` moved the pin, and `make test`, `make lint` and `make wasm` all went green:
# none of them reads `src-tauri/Cargo.lock` with `--locked`, and an unlocked `cargo clippy` rewrites the root
# one in place. The first to see it was the release build, six minutes in, after the image step. So this runs
# FIRST in `make lint`, before anything can rewrite a lockfile, and `--offline` so it asks the lockfile and
# not the network.
set -eu
rc=0
for m in Cargo.toml src-tauri/Cargo.toml; do
    if ! out=$(cargo metadata --locked --offline --format-version 1 --manifest-path "$m" 2>&1 >/dev/null); then
        echo "lockfile-check: FAIL — $(dirname "$m")/Cargo.lock does not hold what $m asks:"
        printf '%s\n' "$out" | sed 's/^/    /' | tail -6
        echo "  ⇒ refresh it (in the image: cargo metadata --format-version 1 --manifest-path $m >/dev/null),"
        echo "    review the diff, and commit it with the change that moved it (often a make core-bump)."
        rc=1
    fi
done
[ "$rc" = 0 ] && echo "lockfile-check: ok — Cargo.lock and src-tauri/Cargo.lock hold what their manifests ask (--locked)"
exit "$rc"
