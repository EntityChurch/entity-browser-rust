#!/bin/sh
# The `image` step of `.entity/build.toml` (`B-480`; BUILD-FILE D3e, §5): the build environment every
# other step runs on, built from `Dockerfile` by the container engine the host already runs builds on.
# It runs as the host (`native`), in a fresh directory where the run hands:
#   ctx/   `Dockerfile` and this script, the only files of the version it reads, so the image is built
#          again only when one of them moves
#   out/   where it writes the image as an OCI image layout
# The base image is named by digest in `Dockerfile` and fetched by the engine (`network = true`).
#
# ⭐ The layout is saved UNCOMPRESSED: a load then keeps the manifest digest (measured: the digest the
# build made, the layout's, and the loaded image's are one), and every step above this one runs on that
# digest, whatever it is on this host. Nothing here or in the build file writes it.
#
# ⭐ **It leaves nothing in the host's podman storage** (core-go `-23-j` CR-23j-1): the build, its base
# image and its layers live in a store of its own in this run's directory, which it removes on the way out,
# inside podman's user namespace, since rootless layers are owned by the namespace's ids. So the layout is
# the image's only copy, and every step above runs on the image the host LOADED from it — the road a machine
# that never built here takes — never on one the build happened to leave behind.
set -eu
tag="localhost/entity-browser-rust-build:image-step"
root="$PWD/store"
run=$(mktemp -d "${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/ebr-image.XXXXXX")
p() { podman --root "$root" --runroot "$run" "$@"; }
gone() {
    podman unshare rm -rf "$root" "$run" 2>/dev/null || rm -rf "$root" "$run"
}
trap gone EXIT
echo "==> image: building Dockerfile with $(podman --version), in a store of its own ($root)"
p build --pull=missing \
    --source-date-epoch="$SOURCE_DATE_EPOCH" --rewrite-timestamp \
    -f ctx/Dockerfile -t "$tag" ctx
echo "==> image: built $(p image inspect --format '{{.Digest}}' "$tag"); saving it as an OCI layout"
p save --format oci-dir --uncompressed -o out "$tag"
echo "==> image: done; removing its store"
