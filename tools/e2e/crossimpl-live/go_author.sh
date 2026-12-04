#!/usr/bin/env bash
# go_author.sh — a LIVE `entity-workbench-go` peer that holds a feed and accepts
# a browser's WebSocket dial. The author half of `make crossimpl-wb-feed-live`.
#
# ## It CONSUMES their peer. It does not reimplement one.
#
# Same rule, and the same hard failure, as `make crossimpl-go` applies to
# entity-core-go's `federation-publish.sh`: if their tree is not there, this
# refuses with a message saying why rather than standing up something of ours
# wearing their name. A rig that fell back to our own peer would measure this app
# against itself and report it as cross-implementation evidence, which is the one
# result worse than no result.
#
# Everything the Go side does here is a verb a person types:
#
#     entity-shell identity create <name>        — mint the author
#     entity-shell post <text>                   — write one entry, signed
#     entity-shell -listen ws://HOST:PORT/ws     — accept inbound dials
#     entity-shell info                          — print the full peer id
#
# No Go code is written by this repo and no file in their tree is touched: the
# binary lands in OUR `target/`, and `HOME` is redirected into it so the author's
# identity and sqlite store never land in the operator's `~/.entity`.
#
# ## Why their peer runs in a CONTAINER, which is not where it started
#
# Two reasons, and the second is the binding one:
#
#  1. This box's agent policy forbids `kill`/`pkill` outright — a sweep here is
#     not local to one seat. So a long-lived host process is a thing this rig
#     could start and could not stop. Under podman the whole lifecycle is
#     `podman run -d` / `podman rm -f`, and no signal is ever sent by hand.
#  2. `AGENTS.md`'s standing rule: the host supplies `make` + `podman`, and every
#     target runs in an image. A host-resident Go daemon is the exception this
#     rig does not need.
#
# `CGO_ENABLED=0` makes their shell a static binary, so the container needs no
# glibc and no Go toolchain — it is the repo's own build image with one file
# mounted in. **Their sqlite store works static** (measured; their driver is pure
# Go), which is the fact that makes this possible at all.
#
# ## Usage
#
#     bash tools/e2e/crossimpl-live/go_author.sh up     # build, post, listen
#     bash tools/e2e/crossimpl-live/go_author.sh down    # stop, keep the store
#     bash tools/e2e/crossimpl-live/go_author.sh clean    # stop and delete it
#     bash tools/e2e/crossimpl-live/go_author.sh info     # their peer id, in full
#
# `up` prints KEY=value lines and nothing else on stdout — the caller turns them
# into environment. That shape, and the guard the caller applies to it, is
# `make crossimpl-go`'s: one stray non-KEY=value line becomes a bogus env var and
# the failure surfaces three layers away from the typo.
set -euo pipefail

WB_REPO="${WB_REPO:-../entity-workbench-go}"
GO_REPO="${GO_REPO:-../entity-core-go}"
POSTS="${XI_POSTS:-3}"
# `feed` (the default): N posts, `-open-access`, a REPL nobody types into.
# `folder` (`crossimpl-wb-folder-live`): no posts, REAL grants, and a REPL the
# spike drives mid-run through a command file (see the listener below).
MODE="${XI_MODE:-feed}"
case "$MODE" in feed|folder) ;; *) echo "!! XI_MODE must be feed or folder (got '$MODE')" >&2; exit 1 ;; esac
IDENTITY="${XI_IDENTITY:-xi-$MODE-author}"
IMAGE="${XI_IMAGE:-entity-browser-rust-build}"

# --- THE COUNTERPART IS A PAIR TOO, and that cost this rig its first result ----
#
# `entity-workbench-go` is an app over a kernel it links by PATH: its
# `entitysdk/go.mod` carries `replace go.entitychurch.org/entity-core-go/core =>
# ../../entity-core-go/core`. So "the author is workbench-go at 1f0879b" is HALF a
# posture, exactly as "this app at cd80ed0f" is half of ours — and the other half
# is a sibling checkout another seat is editing right now.
#
# **Measured 2026-10-02, 44 minutes apart, same rig, same two refs:** the first
# run handshook and read three entries; the second was refused at
# `hello` with `400 invalid_request: hello.timestamp is required`. Nothing in
# either named repo had moved. `entity-core-go/core/protocol/connect.go` was
# edited at 14:15 — uncommitted, by another seat, implementing conformance unit
# 0.8.3.22 — and our hello does not carry the member it now requires.
#
# That is the `CORE_RUST_REF` lesson arriving from the other direction: a pair
# that moved mid-campaign invalidates every comparison straddling the move, and
# a rig that cannot NAME the counterpart's kernel cannot tell a conformance
# defect from a neighbour's work in progress.
#
#   XI_CORE_GO_REF=HEAD   → archive BOTH trees at a ref into our target/ and
#                           build there, with a go.work replace onto the pinned
#                           kernel. Nothing of theirs is read but git objects.
#   (unset)               → build from the checkouts as they are, and print
#                           loudly when either is dirty. Fine for iterating,
#                           never for a number anybody quotes.
CORE_GO_REF="${XI_CORE_GO_REF:-}"
WB_REF_PIN="${XI_WB_REF_PIN:-HEAD}"

# --- The slot, and why one exists here too ------------------------------------
# This box has four worktrees of this repo and the WebRTC rig earned the lesson
# the hard way: every gate that opens with a teardown destroys a parallel seat's
# in-flight run, and the victim sees a spike failure, i.e. it reads as a product
# defect. One knob moves the port AND the state dir AND the container names, so a
# second seat shares nothing with the first.
SLOT="${XI_SLOT:-0}"
case "$SLOT" in ''|*[!0-9]*) echo "!! XI_SLOT must be 0-9 (got '$SLOT')" >&2; exit 1 ;; esac
[ "$SLOT" -gt 9 ] && { echo "!! XI_SLOT must be 0-9 (got $SLOT)" >&2; exit 1; }
SFX=""; [ "$SLOT" -ne 0 ] && SFX="-$SLOT"

# 9311 is clear of every port this repo binds (8480 serve, 8092+ e2e dist,
# 4071+ signaling, 4444/4446+ grids, 9201 http-poll) with the ×10 stride applied.
GO_PORT=$(( 9311 + SLOT * 10 ))
STATE="$PWD/target/crossimpl-live/slot$SLOT"
GO_HOME="$STATE/home"
BIN="$STATE/bin/entity-shell"
LOG="$STATE/author.log"
CTR="xi-live-author$SFX"

say() { echo "$@" >&2; }   # stdout is reserved for KEY=value

# One-shot verb against the author's own store, in the image. Each call is its
# own container: slower than a REPL, and the only shape in which this rig can
# both start and stop what it starts.
once() {
  podman run --rm -i --security-opt label=disable --network host \
    -v "$STATE:/state" -v "$BIN:/entity-shell:ro" \
    -e HOME=/state/home -w /state \
    "$IMAGE" /entity-shell "$@"
}

require_their_tree() {
  if [ ! -f "$WB_REPO/shell/cmd/entity-shell/main.go" ]; then
    say "FATAL: no $WB_REPO/shell/cmd/entity-shell — this rig RUNS"
    say "       entity-workbench-go's own peer; it does not reimplement one."
    say "       Point WB_REPO at a checkout, e.g."
    say "         make crossimpl-wb-feed-live WB_REPO=/path/to/entity-workbench-go"
    exit 1
  fi
  if ! command -v go >/dev/null 2>&1; then
    say "FATAL: no \`go\` on this host, and the author is a Go binary."
    say "       Unlike every other target here this one cannot be containerized"
    say "       away: the author is THEIR implementation, built from THEIR tree,"
    say "       and their go.work resolves \`replace\` paths to entity-core-go."
    exit 1
  fi
}

# Their ref, printed and exported — the `build posture` block the WebRTC rig
# earned. A cross-impl result that cannot name which commit of the other
# implementation produced it is not re-derivable, so it is not evidence.
# **Both halves of their pair**, because only one of them is the app.
ref_of() {
  local repo="$1" ref dirty
  ref=$(git -C "$repo" rev-parse --short HEAD 2>/dev/null || echo unknown)
  dirty=$(git -C "$repo" status --porcelain 2>/dev/null | head -1)
  printf '%s%s' "$ref" "${dirty:+-dirty}"
}
their_ref() { ref_of "$WB_REPO"; }
their_kernel_ref() { ref_of "$GO_REPO"; }

# Lay a ref down as a tree in OUR target/, the way `CORE_RUST_REF` does it: a
# `git archive` of committed objects, so a dirty working tree cannot reach the
# build at all. Read-only on their side by construction — `git archive` writes
# nothing and takes no lock.
archive_ref() {
  local repo="$1" ref="$2" dest="$3"
  rm -rf "$dest"; mkdir -p "$dest"
  git -C "$repo" rev-parse --verify "$ref^{commit}" >/dev/null 2>&1 || {
    say "!! $repo has no ref '$ref'"; exit 1; }
  git -C "$repo" archive "$ref" | tar -x -C "$dest" || {
    say "!! could not archive $repo at $ref"; exit 1; }
  git -C "$repo" rev-parse --short "$ref^{commit}"
}

# Where the build happens, and against which kernel. Sets WB_SRC + the two refs
# the posture reports.
resolve_sources() {
  if [ -z "$CORE_GO_REF" ]; then
    WB_SRC="$WB_REPO"
    WB_REF_USED="$(their_ref)"
    GO_REF_USED="$(their_kernel_ref)"
    case "$WB_REF_USED$GO_REF_USED" in
      *dirty*)
        say "   ⚠ UNPINNED and DIRTY — workbench-go $WB_REF_USED over core-go $GO_REF_USED."
        say "     A result taken here is not re-derivable: core-go is a path dependency"
        say "     of their app and another seat edits it. Pin with XI_CORE_GO_REF=HEAD"
        say "     before quoting anything." ;;
    esac
    return
  fi
  say ">> pinning the counterpart: workbench-go @ $WB_REF_PIN over core-go @ $CORE_GO_REF"
  WB_SRC="$STATE/src/workbench-go"
  local go_src="$STATE/src/core-go"
  WB_REF_USED="$(archive_ref "$WB_REPO" "$WB_REF_PIN" "$WB_SRC")"
  GO_REF_USED="$(archive_ref "$GO_REPO" "$CORE_GO_REF" "$go_src")"
  # A go.work replace outranks the module-level `replace` their `entitysdk/go.mod`
  # carries, so the pinned kernel is what every module in their workspace sees —
  # and the edit lands in OUR copy, never in their tree.
  ( cd "$WB_SRC" \
    && go work edit -replace "go.entitychurch.org/entity-core-go/core=$go_src/core" \
                    -replace "go.entitychurch.org/entity-core-go/ext=$go_src/ext" ) || {
    say "!! could not point their workspace at the pinned kernel"; exit 1; }
}

stop_author() { podman rm -f "$CTR" >/dev/null 2>&1 || true; }

case "${1:-up}" in
  down)  stop_author; say ">> go author (slot $SLOT) stopped"; exit 0 ;;
  clean) stop_author; rm -rf "$STATE"; say ">> go author (slot $SLOT) stopped and its store deleted"; exit 0 ;;
  info)
    [ -x "$BIN" ] || { say "!! no author built in slot $SLOT"; exit 1; }
    once -identity "$IDENTITY" -storage sqlite info
    exit 0 ;;
  up) ;;
  *) say "usage: go_author.sh up|down|clean|info"; exit 1 ;;
esac

require_their_tree
mkdir -p "$STATE/bin" "$GO_HOME"
stop_author

# --- Refuse a port we did not bind -------------------------------------------
# Not "sweep it": the rig next door learned that a sweep is how one gate takes
# another seat down — and here it could not sweep even if it wanted to. The
# container is gone by now, so anything still holding the port is a stranger.
if ss -ltn "sport = :$GO_PORT" 2>/dev/null | grep -q LISTEN; then
  say "!! :$GO_PORT (slot $SLOT's Go author) is held by a process this rig did not start."
  say "   Refusing. The browser would dial a stranger and every assertion below"
  say "   would be about somebody else's peer."
  say "   Run in another slot:  make crossimpl-wb-feed-live XI_SLOT=1"
  exit 1
fi

resolve_sources
say ">> building entity-workbench-go's entity-shell (app $WB_REF_USED over kernel $GO_REF_USED)"
# Built from a directory where THEIR go.work and THEIR `replace` directives to
# entity-core-go resolve. `-o` points into our tree, so nothing of theirs moves.
# `CGO_ENABLED=0` for the static link the container needs — and it is a real
# difference from how an operator builds their shell, so it is stated here rather
# than left for somebody to discover in a stack trace.
( cd "$WB_SRC" && CGO_ENABLED=0 go build -o "$BIN" ./shell/cmd/entity-shell ) || {
  say "!! their entity-shell did not build — this is a finding about THEIR tree,"
  say "   not about this rig. Report the compiler output above as-is."
  exit 1
}

# --- The author identity, created once and reused ----------------------------
# A persistent store needs a persistent peer id (their own `-storage` help says
# so: the tree is peer-id-namespaced, so a fresh keypair per run writes a
# namespace the next run cannot see). So the identity is created only when
# absent, and `up` is re-runnable.
if ! once identity list 2>/dev/null | grep -q "$IDENTITY"; then
  say ">> minting the Go author identity '$IDENTITY'"
  once identity create "$IDENTITY" >&2
fi

# `info` is the ONE place their operator surface prints a peer id in full —
# `identity list`, `peer ls` and the REPL banner all truncate to 12-14
# characters. Noted because it is a real finding about their surface, not a
# convenience here: a publisher whose id cannot be read off their own screen
# cannot be followed by anybody who is not already connected to them.
GO_PID=$(once -identity "$IDENTITY" -storage sqlite info 2>/dev/null \
         | awk '/^PeerID:/ {print $2}' | tr -d '\r')
case "$GO_PID" in
  ''|*[!1-9A-HJ-NP-Za-km-z]*) say "!! could not read the author's peer id from their \`info\`"; exit 1 ;;
esac
[ "${#GO_PID}" -ge 40 ] || { say "!! their \`info\` returned a short id ('$GO_PID') — a truncated id would be followed by nobody"; exit 1; }

# --- The decoy, for the gate's own negative control ---------------------------
# A SECOND real Go identity in the same store that NOTHING ever listens on. It
# exists so `XI_FALSIFY=wrong-peer` can follow a peer id that is well-formed,
# genuinely minted by their implementation, and unreachable — which is the only
# way to show that the entries in a green run came from the connection rather
# than from anywhere the reader might have looked. A hand-mangled id would test
# the id parser instead.
if ! once identity list 2>/dev/null | grep -q "$IDENTITY-decoy"; then
  once identity create "$IDENTITY-decoy" >&2
fi
DECOY_PID=$(once -identity "$IDENTITY-decoy" -storage sqlite info 2>/dev/null \
            | awk '/^PeerID:/ {print $2}' | tr -d '\r')

# --- The entries ------------------------------------------------------------
# Posted with their `post` verb, one invocation each, into their sqlite store.
# **Idempotent by count, not by flag:** re-running `up` on an existing store tops
# the feed up to POSTS rather than doubling it, so an operator iterating on the
# browser half does not silently change the number the gate asserts.
if [ "$MODE" = "feed" ]; then
feed_count() {
  once -identity "$IDENTITY" -storage sqlite feed 2>/dev/null \
    | sed -n '1s/^\([0-9]*\) entries.*/\1/p'
}
have=$(feed_count); have=${have:-0}
if [ "$have" -lt "$POSTS" ]; then
  say ">> posting $(( POSTS - have )) entr(ies) on the Go side (have $have, want $POSTS)"
  i=$have
  while [ "$i" -lt "$POSTS" ]; do
    i=$(( i + 1 ))
    once -identity "$IDENTITY" -storage sqlite \
      post "post $i from a Go peer, read live" >/dev/null 2>&1 || {
        say "!! their \`post\` failed on entry $i"; exit 1; }
  done
fi
# **Assert the consequence, not the call.** `post` exiting 0 is not an entry in
# the tree, and a feed one entry short would make the browser's count assertion
# fail for a reason on the far side of the connection.
have=$(feed_count)
[ "${have:-0}" -ge "$POSTS" ] || {
  say "!! the Go author's own \`feed\` reports ${have:-0} entries, wanted $POSTS."
  say "   The browser half would then fail on a count, pointing at the transport."
  exit 1
}
say ">> the Go author holds $have entries (their own \`feed\` says so)"
fi

# --- The listener ------------------------------------------------------------
# `-listen ws://…` is the browser-dialable form (`shellboot/peer_manager.go`'s
# `parseListenAddr` → `ap.ListenWebSocketReady`); a bare `host:port` would bind
# TCP, which no browser can speak.
#
# ⚠ **The REPL needs a stdin that never EOFs, and that cost a measured hour.**
# `entity-shell` with no trailing verb runs `RunREPL(os.Stdin, …)` and exits when
# stdin closes — so a detached start with `< /dev/null` prints `listening on
# 0.0.0.0:9311` and is gone before the next command runs. The port is then
# unbound while the log says it is listening, which reads as a broken listener on
# THEIR side. `podman run -d -i` holds stdin open and is the whole fix.
#
# `-open-access` is THEIR dev flag for wildcard grants. Ours is the same posture
# by a different route (`debug_open_grants: true` in `PeerManager`), so this gate
# proves nothing about authorization on either side — stated here and in the
# spike, because it is the caveat a green run invites somebody to forget.
: > "$LOG"
CMDS="$STATE/cmds"
if [ "$MODE" = "folder" ]; then
  # ⭐ **Real grants, and a REPL the spike types into while the browser runs.**
  # A folder gate is about the share, so `-open-access` would make it prove
  # nothing. Their REPL reads `tail -f` of a file in the mounted state dir: the
  # spike appends a line, their reply lands in `podman logs`. `tail` runs INSIDE
  # the container, so `podman rm -f` still stops everything this rig started.
  say ">> starting the Go author's WebSocket listener on :$GO_PORT (real grants, REPL on $CMDS)"
  : > "$CMDS"
  podman run -d --rm --name "$CTR" \
    --security-opt label=disable --network host \
    -v "$STATE:/state" -v "$BIN:/entity-shell:ro" \
    -e HOME=/state/home -w /state \
    "$IMAGE" sh -c "tail -n +1 -f /state/cmds | /entity-shell -identity '$IDENTITY' -storage sqlite -listen 'ws://0.0.0.0:$GO_PORT/ws'" >/dev/null
else
say ">> starting the Go author's WebSocket listener on :$GO_PORT (-open-access)"
podman run -d -i --rm --name "$CTR" \
  --security-opt label=disable --network host \
  -v "$STATE:/state" -v "$BIN:/entity-shell:ro" \
  -e HOME=/state/home -w /state \
  "$IMAGE" /entity-shell \
    -identity "$IDENTITY" -storage sqlite \
    -listen "ws://0.0.0.0:$GO_PORT/ws" -open-access >/dev/null
fi

# Wait on the PORT, not on the log line — the log line is what lied above.
bound=0
for _ in $(seq 1 80); do
  podman logs "$CTR" > "$LOG" 2>&1 || true
  if ss -ltn "sport = :$GO_PORT" 2>/dev/null | grep -q LISTEN; then bound=1; break; fi
  sleep 0.25
done
if [ "$bound" -ne 1 ]; then
  say "!! the Go author did not bind :$GO_PORT within 20s. Their log:"
  sed 's/^/     /' "$LOG" >&2
  exit 1
fi
say ">> bound. Their listener says:"
grep -m1 "listening on" "$LOG" | sed 's/^/     /' >&2 || true

# KEY=value only, on stdout.
cat <<EOF
XI_GO_PID=$GO_PID
XI_DECOY_PID=$DECOY_PID
XI_GO_PORT=$GO_PORT
XI_GO_POSTS=$POSTS
XI_WB_REF=$WB_REF_USED
XI_CORE_GO_REF_USED=$GO_REF_USED
XI_PINNED=$([ -n "$CORE_GO_REF" ] && echo yes || echo no)
XI_SLOT=$SLOT
XI_WB_CMDS=$CMDS
XI_WB_CTR=$CTR
EOF
