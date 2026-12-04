# `crossimpl-live` — a browser, another implementation's peer, one connection

```bash
make crossimpl-wb-feed-live XI_CORE_GO_REF=HEAD      # the gate, reproducible
make crossimpl-wb-feed-live XI_FALSIFY=no-listener    # a neuter — must FAIL
make crossimpl-wb-feed-live XI_FALSIFY=wrong-peer     # the other neuter
make crossimpl-wb-feed-live XI_SLOT=1                 # a parallel seat
bash tools/e2e/crossimpl-live/rig.sh teardown
bash tools/e2e/crossimpl-live/go_author.sh info        # their peer id, in full
```

## What this exists for

Every cross-implementation result this repo held before it was **bytes somebody
published**: a vendored Go emission walked off disk (`crossimpl_feed`), a live
core-go origin fetched over HTTP (`crossimpl_go_live`), a site root compared
against their encoder (`crossimpl-site`). Every one is *a publisher writes, a
consumer reads a published tree.*

And the live gates were the mirror image — `spike_feed_over_webrtc.py` reads a
feed over a real §6.5 data channel and says so in its own caveats: *"Nothing
cross-implementation. Both sides are this app."*

**Nothing in this ecosystem had opened a connection between two
implementations' peers.** This rig does, and reads a feed over it.

| gate | impls | live connection | what carries the feed |
|---|---|---|---|
| `crossimpl_feed` | two | no | a directory of their bytes |
| `crossimpl_go_live` | two | no (HTTP) | their signed root at an origin |
| `spike_feed_over_webrtc` | **one** | yes | a §6.5 data channel |
| **`crossimpl-wb-feed-live`** | **two** | **yes** | **a WebSocket to their peer** |

## The three pieces

| | what | lifecycle |
|---|---|---|
| `go_author.sh` | **THEIR** `entity-shell`: `identity create`, N × `post`, `-listen ws://…` | `podman run -d -i` / `podman rm -f` |
| `rig.sh` | `cors-serve.py` over `dist/`, one Selenium Firefox, the controls, the drive | same |
| `spike_feed_from_go.py` | the browser: `connect` → `follow` → read, and the assertions | a WebDriver session |

**Every process is a container, and that is a constraint rather than taste.**
This box's agent policy forbids `kill`/`pkill` outright, so a rig that starts a
host daemon is a rig that cannot stop what it started. It also happens to be
`AGENTS.md`'s standing rule. The first cut of `go_author.sh` ran their shell on
the host under `tail -f /dev/null` and left a listener nobody could stop — the
mistake is recorded because the fix (`podman run -d -i`, which holds stdin open
for the REPL) is also the neater answer.

## Three things that cost real time, in the order they bit

**1. Their REPL exits on EOF, and the log says it is listening either way.**
`entity-shell` with no trailing verb runs `RunREPL(os.Stdin, …)`. Started with
`< /dev/null` it prints `listening on 0.0.0.0:9311` and is gone before the next
command runs — so the port is unbound while the log claims a listener, which
reads as a defect on their side. The rig **waits on the port, never on the log
line**, and holds stdin open with `podman run -d -i`.

**2. Their operator surface never prints a peer id in full — except `info`.**
`identity list`, `peer ls` and the REPL banner all truncate to 12–14 characters.
`entity-shell info` is the one place the whole id appears, which is why the rig
reads it there. Routed to them as a finding: a publisher whose id cannot be read
off their own screen cannot be followed by anybody not already connected.

**3. ⭐ THE COUNTERPART IS A BUILD PAIR TOO.** `entity-workbench-go` links
`entity-core-go` by path with no cross-repo lockfile — exactly how we link
`entity-core-rust`. So *"the author is workbench-go at 1f0879b"* is **half** a
posture, and the other half is a sibling checkout another seat is editing.

> Measured 2026-10-02, two runs **44 minutes apart**, both named refs unchanged:
> the first handshook and read three entries; the second was refused at `hello`
> with `400 invalid_request: hello.timestamp is required`. Nothing in either
> named repo had moved. `entity-core-go/core/protocol/connect.go` was edited at
> 14:15 — uncommitted at the time, committed shortly after as `0d70141`
> (conformance unit 0.8.3.22) — and `entity-core-rust`'s hello does not carry the
> member it now requires.

That is this repo's own `CORE_RUST_REF` lesson arriving from the other direction,
and it is why `XI_CORE_GO_REF` exists: it `git archive`s **both** their trees at
a ref into our `target/` and points their workspace at the pinned kernel with a
`go work edit -replace` in **our** copy. A rig that cannot name the counterpart's
kernel cannot tell a conformance defect from a neighbour's work in progress — and
without the pin this gate would have reported an interop break as a feed defect.

## Reading a failure

Read the `connect` line **first**.

| what you see | what it is |
|---|---|
| `✗ connect … hello refused: 400` | a **wire** finding about the two kernels. Not a feed finding. The pair at the top of the run is what makes it attributable |
| `✗ connect … CloseEvent code 1006` | nobody is listening — the author's container died, or you are in the `no-listener` neuter |
| connected, `entries=0 via=None` | a route that never resolved. The `feed-route:` lines are the channel; their **absence** means the walk never ran |
| connected, `via='feed.via.published'` | the reader found bytes at an origin. The author publishes no signed root, so this is not a fallback working — it is the reader looking where it should not |

## Known ports

`8095` dist · `4458` grid · `9311` their peer, `×10` per `XI_SLOT`. Disjoint from
every other rig here by construction: `make e2e-worker` holds 8092, the WebRTC
rig 8092/4071/4446/4447, `make serve` 8480, http-poll 9201. The WebRTC rig's
`RTC_SLOT` note is the reason — a shared port between two gates is not a
collision hazard, it is a demolition one, and the victim reads it as a product
defect.
