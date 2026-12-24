# `tools/core-patches/` — our patches to `entity-core-rust`'s `bindings/`

> ⭐ **THE ROAD AGAIN, FOR THEIR LANES — 2026-12-10 (e).** core-rust's `-10-e` (*two seats, one tree*) gives us
> lanes in their tree: in ours (`sdk-conventions/*` but `port`, `wasm-worker-*`) we land from our own clone; **in theirs,
> and in a seam they have claimed (`bindings/sdk`, `sdk-conventions/port` during C1), we send a patch and they land
> it.** Such a patch is a `git format-patch` series under `<date-letter>/`, made in our clone at a named base commit,
> gated by THEIR `make lint`/`make test` there, and named in a packet. It is deleted when they land it. The banner
> below is history.

> ⛔ **RETIRED AS THE ROUTING ROAD, 2026-11-13.** The operator: *"you own Entity Core Rust … we can't
> have these patches sitting around all over the place."* A change to `entity-core-rust` is now
> **committed in their tree by us**, gated by their `make lint` / `make test`, and pushed to
> **`origin` only** (`AGENTS.md`). Every patch that lived here had landed (K-29 `beb1324`, K-31/K-32
> `b056bed`, K-33 `1d862ed`) and was deleted; git history has them. **What remains is the measuring
> knob** — `CORE_RUST_PATCH=<file>` (`tools/core-pin.sh`) still builds a pinned `REF` + a patch for an
> A/B, and that is the only reason to put a file here now. Nothing below this banner is the road.

**A patch here is a deliverable, not a dependency.** It is work *we* owe the
kernel seat, written and measured *here*, and routed to them to commit. Nothing
in `src/` may depend on the symbols a patch adds until it has landed in their
tree — see "the ordering" below, which is the whole reason this directory is not
a vendor fork.

⭐ **Live: `2026-12-17-p/`** — `BR-17h-1`, each build step applied armed with the caller's capability, on core-rust
`3d84c9f8`. **Held, not routed**: in our lane, but it fails `build_on_the_host` and `BF-12` because the supervisor
refuses the step's input (the caller may not `get` the held bundle; WORKLOAD §4.2 row 1), which is arch's to rule.
⭐ **Kept: `2026-12-17-h-delegated-token/`** — the salvage of `AUDIT-2026-12-17-h` row 6 (an SDK mint of a token delegated to
a remote, and its keep; one falsified row), on core-rust `c3409809`. **Not routed**: the audit ruled a token is
handed only where B writes into the caller's tree, so this is a measured reference, exported 12-20 (e) when our old
clone's build was cleared so it lives on more than one disk. Before it: ⭐ **no live file from 2026-12-09 (l).** The last pin patch (`B-345-read-for-write-on-311d17a6.patch`, `B-345`
phase 2's `HostPeer::read_for_write`) was deleted when our tree began running at their `dev` again (`B-349`).
`K-72-experiment.patch` is a measurement kept for its record.

## Why the patch lives in our tree

`bindings/{sdk,shell,wasm-worker-*}` in `entity-core-rust` is ours to fix
(`AGENTS.md`), and that seat routinely answers an ask with *"yours to patch; we
review the patch"* — `K-13`/`K-14` say it in as many words
(`ROUTING-2026-11-05-b-entity-browser-rust-k-12-is-built-…`, their tree).

But `AGENTS-STANDARD`'s golden rule is that **a sibling's git is read-only from
here**, and the gate they name for such a patch is `make wasm`. Those two had no
intersection: the only way to compile a patch was to write it into their working
copy — the thing the rule forbids, and also how this box has twice produced a
measurement reproducible from no commit in either repo
(`docs/agents/memory/cross-repo-routing-and-claims.md`).

So the patch is a committed file here, and it is applied to a **`git archive`
export we own**, inside our own cache, never to their checkout.

## How to build and measure one

```bash
REF=174a718                                     # their commit, the base
P=tools/core-patches/K-13-K-14-content-verbs.patch

make wasm            CORE_RUST_REF=$REF CORE_RUST_PATCH=$P   # the gate they name
make test-core-pin   CORE_RUST_REF=$REF CORE_RUST_PATCH=$P CRATE=entity-sdk
make clippy-core-pin CORE_RUST_REF=$REF CORE_RUST_PATCH=$P CRATE=entity-wasm-worker-protocol
```

Three verbs because **each is blind to what the next one sees**, and a patch
measured by only the first reads as fully gated:

| verb | what it proves | what it cannot see |
|---|---|---|
| `make wasm` | the wire crates cross-compile for wasm32, and our own tree still builds against the patched kernel | compiles no `#[cfg(test)]` code at all |
| `test-core-pin` | a native crate's own suite **executes** (`entity-sdk`: 266/0 + the patch's own tests) | wasm-only crates are empty natively |
| `clippy-core-pin` | a wasm-only crate's test module **type-checks** | type-checking is not passing; those tests need a runner neither tree has |

`core-pin.sh`'s header carries the rest. Three properties worth knowing without
opening it:

- **The pin identity becomes the pair `(their commit, our patch bytes)`** —
  `<sha>+p<sha256-of-patch[0:7]>` — so a patched build cannot collide with the
  base commit's pin, gets its own `target-pin-<tag>`, and is stamped
  `entity-core-rust 174a718+p80c342e` rather than as a commit that does not
  contain the code it was built from.
- **A patch that does not apply is refused**, and leaves no half-patched pin.
  So is a `CORE_RUST_PATCH` naming a file that does not exist — otherwise it
  would build as if unpatched and report clean.
- **`CORE_RUST_PATCH` requires `CORE_RUST_REF`.** A patch has to have a base
  commit; *"whatever is checked out next door"* is not one.

## The ordering, and it is load-bearing

1. Write the patch here. Measure it with all three verbs above.
2. Route it to `entity-core-rust` as a packet, with the base sha and the
   measurements.
3. **They commit it.**
4. *Then* our consumer half may be written, and the row that wanted it closes.

⛔ **Step 4 cannot be folded into step 1.** Our committed tree must build against
their committed tip — a `src/` that only compiles under `CORE_RUST_PATCH=` is
green against a kernel that does not exist, and breaks for the next session,
which has no reason to pass the flag.

## Retiring one

When the patch lands upstream, **delete the file** — do not leave it as a
record. A patch file that no longer applies (because its own content is now in
the base) is indistinguishable from one that has gone stale, and
`core-pin.sh` refuses both identically. The record of what was routed lives in
`docs/status/TRACKER-entity-core-rust.md` and in the packet.
