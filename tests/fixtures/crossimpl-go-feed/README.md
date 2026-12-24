# `crossimpl-go-feed` — corridor ①, cut both ways

**These bytes are not ours.** They are the byte-for-byte output of
`entity-workbench-go`'s `publish/cmd/crossimpl-feed`, vendored so the corridor
gate runs in `make test` with no Go toolchain on the host.

| | |
|---|---|
| produced by | `entity-workbench-go` `dev` @ `fa1ce43` (re-vendored 2026-12-08 (h); first vendored at `779616d`) |
| delivered in | their `ROUTING-2026-09-15-c-entity-browser-rust-corridor-one-is-cut-both-ways-…`; re-cut per their `ROUTING-2026-12-08-g-entity-browser-rust-BR-08I-1-IS-FIXED-…` |
| read by | `src/probes/crossimpl_feed.rs` (`make test`) |
| publisher | `2KAoCfAP6ZZyLmS9wYz4rUmpehd4JMeek32NLN58R3ehpi` |

Re-cut — deterministic, so a copy can be checked rather than trusted:

```sh
cd ../entity-workbench-go && go run ./publish/cmd/crossimpl-feed -out ~/.cache/scratch/corridor
diff -r ~/.cache/scratch/corridor/feed-only tests/fixtures/crossimpl-go-feed/feed-only
diff -r ~/.cache/scratch/corridor/peer-root-curated tests/fixtures/crossimpl-go-feed/peer-root-curated
```

⛔ **Their `peer-root` cut is not vendored: it has never been reproducible.** A whole-peer scan commits the
peer's own bootstrap capabilities and their signatures, which are stamped at mint, so four runs of identical code
give four roots (their measurement, reproduced here). The generator prints `reproducible: yes|NO` per cut. Until
2026-12-08 (h) we vendored it, and it also declared `"/"` over keys relative to its peer (their `BR-08i-1`, fixed at
`94fd701`); our reader's mirror defect hid that (`B-334`/`B-336`).

## Two cuts, because one measures neither rule

| cut | declared prefix | bindings | root | entry signatures committed |
|---|---|---|---|---|
| `peer-root-curated/` | `/{peer}/` | 71 | `de4cfaf4…a7a6189` | **34 / 34** |
| `feed-only/` | `app/feed/` | 37 | `6ab44c0e…4636a9` | **0 / 34** |

**The re-vendor moved one entity in `feed-only`, and why:** its root's `system/signature` lost the `algorithm`
field (core `0.8.3.31`: *`algorithm` is gone*; our emitter already omits it). Manifest, trie root and every entry
are byte-identical to `779616d`.

The pair is **`FEED-14`** (arch's `A-36` proposal §4.5): a feed published over a
prefix that excludes the signature location, read by a static reader with no
second channel, must yield **zero attributed entries** — with the same feed
published over the peer root yielding **every** entry attributed as the
anti-vacuity arm.

`peer-root-curated/` is the peer root with the content set chosen rather than derived from the prefix
(`FEED-15`): the signatures are in it and the peer's private bindings, which this cut's peer does hold, are not.

## Why 34 entries

Against their pinned **32**-entry page size, so the oldest entry lives on an
index page the head's `current` does not name. Every feed fixture on either seat
before this one was a single page, which left `FEED-R12` unfalsifiable on both
simultaneously.

## ⚠ This is a wire artifact

Regenerating it is a **wire event**, not a test fix. If these bytes move without
a deliberate change on their side, either their encoder moved or ours did, and
the question is which. Entry `created_at` is inside the hashed bytes, so an
unpinned clock on their side moves all 34 entry hashes *and* all 34 signature
paths — they pin the instant for exactly this reason.

## What a green run does and does not establish

**Does:** their publisher and our consumer agree end to end — manifest, root
signature, trie walk, §4.2 index across a page boundary, two-hop entry bodies,
and `FEED-R4`'s per-entry verdict. Per `[ADR-0012]` this is a different class of
evidence from `J-4`, which compared two **encoders**: two producers agreeing is
not evidence that a reader is right.

**Does not:** anything about the live road, about two peers, or about a
publisher that changes between reads.
