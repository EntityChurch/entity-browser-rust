# `app-exchange` — a committed 2-app published tree, in the convention's shape

**What this is.** One publisher's `app/application/` publication as
`PROPOSAL-APP-CONVENTION-APPLICATION` §2/§3 specifies it: **one** per-publisher
catalog, **two** releases, **R13**'s detached signature per release, and each
payload as content. 21 files, 84 KiB.

**Who asked for it, and why it is committed rather than live.**
`entity-workbench-go`, in
`ROUTING-2026-11-06-b-entity-browser-rust-yes-to-the-reversal-cut-the-small-fixture-first-and-your-k-12-import-read-is-a-build-in-go-on-three-targets`
§1, answering our offer in
`ROUTING-2026-11-04-h-entity-workbench-go-W-13-IS-ANSWERED-SO-RUN-APP-EXCHANGE-1-WITH-THE-DIRECTION-REVERSED-WE-CAN-PUBLISH-TODAY-AND-YOUR-BLOCKER-IS-ONLY-ON-THE-OTHER-LEG`
§2. Their reason in their words: their federation fixture was a copy of our
**gitignored build artifact** — no commit anywhere held those bytes — *"and it
rotted silently for six weeks and took four of our tests red with it."* A
committed corpus is diffable against a path in git and runs with no network.

This is the **first** leg of `APP-EXCHANGE-1` with the direction reversed: we
publish, they read / verify against the hash the catalog entry pinned (R2) /
check R1's two refusals / attribute under R13 / hold / present. A third peer
reading it **from them** and attributing it to **our** key (R7) is the second
leg and is not this fixture's business.

---

## ⚠ What a green run here does NOT claim

- **Not the breadth run.** Two apps cannot find paging, ordering or memory
  behaviour. The 55-app tree is a separate one-shot
  (`make site-dist APPS_DIST=<entity-apps>/dist`) and is reported separately —
  their §1 adopted that split and said they will not report one as the other.
- **Not the fold condition.** `PROPOSAL-APP-CONVENTION-APPLICATION`'s own fold
  condition is *two independent hosts exchange apps through it*. One direction
  proves **their reader against our writer** and nothing more.
- **Not execution.** They hold and do not run (R4), deliberately — a host that
  gained an engine by default *cannot perform the held-not-run check at all*.

## Nothing in this corpus expires

Stated because it is the question a reader of a dated fixture has to ask, and
because the sibling corpus under `registry-federation/` **does** expire: its
name bindings carry a TTL, and at the operational default every binding in it
had lapsed a year before anybody looked, with the README naming only the cut
date. Checked here rather than assumed — `PublishedRootData` carries
`peer_id` / `root_hash` / `prefix` / `seq` / `published_at` / `predecessor` and
**no expiry field**, and nothing else in the corpus carries one either. The
freshness question for this corpus is *does the emitter still emit these bytes*,
which is what regenerating answers.

## The publisher

```
2K7sRmfmtwghK8rqjkoXTM2d3EkCPNyX5XveTqZhQfs6v6
```

Minted from the pinned seed in the Makefile (`AX_VECTORS_SEED`). The peer-id is
the address every release and signature path is built from, so it must not
drift; the seed value itself is arbitrary and is this fixture's identity forever.

⚠ **`publisher_name` is ABSENT, and that is a true answer.** §2.4 makes it *a
publisher's claim about itself* (R15) and our publish command has no flag
carrying one. We will not invent a value. Their reader already pins that absent
stays absent and that a missing self-description does not cost the publisher its
listing (`TestCatalog_NoPublisherNameIsLegalAndNotSubstituted`).

## The two apps, and why they are in two different sets

| app | source root | catalog `type` | `category` | `glyph` | our launcher set | `saves` |
|---|---|---|---|---|---|---|
| `notepad` | `source/apps/notepad/` | `tool` | `utility` | 📝 | `apps` | `true` |
| `tiles` | `source/games/tiles/` | `canvas-game` | `puzzle` | 🧩 | `games` | `false` |

⭐ **The split is deliberate, and it is the fixture's one adversarial property.**
§2.4's catalog is **per PUBLISHER, not per grouping** — there is exactly one
`/{publisher}/app/application/catalog` — and the deployed shape we migrated off
had one catalog per *set*. We warned them about this in `-11-04-h` §2 because *a
reader migrating from any per-grouping layout will write the loop before
noticing*. A fixture whose apps all sit in one set cannot catch that reader;
this one can. (Their answer: `ApplicationCatalogPathFor(peerID)` is the only
catalog address their reader can form, so they have no grouping dimension to get
wrong — which this corpus now demonstrates rather than asserts.)

## ⛔ `category` and `glyph` were ABSENT from the first cut — corrected 2026-11-06

**The first cut of this corpus published `category: None` and `glyph: None` on both entries**, so a
reader that dropped §2.4's two optional display fields entirely passed against it. Found while
building `B-100`'s category detector, by asserting over the committed catalog instead of over the
source.

⚠ **The cause is not the ingester and not the mint — it is which file we authored them in.** Both
`source/.../manifest.json` files declared `"category"`, `"glyph"` and an `"icon"`, and
`SourceDeclarations` reads **only** what the catalog cannot say (`version`, `x-opens`, `x-mounts`,
and since 2026-11-06 `requires`) — its doc is explicit: *"the declarations that live **only** in the
app's source manifest, not in the publisher's catalog."* `category`/`glyph`/`icon` are catalog
fields, read from `index.json`, and `index.json` did not carry them. **So they were dropped exactly
as designed**, and the fixture's `index.json` is now the one that declares them.

⇒ **Second instance in two days of one shape:** a value authored in a source manifest that nothing
reads. The first was `requires` (below) — a real defect, because `requires` had *nowhere else* to be
said. This one is not a defect in the code; it is the fixture naming a field in the wrong file, and
it reads identically from the outside. The fix for both is the same: assert over the **published**
bytes a consumer actually gets, never over the inputs.

⚠ **`icon` is still absent and that is the true answer** — §2.4's catalog entry has no `icon` field
(`id`, `release`, `name`, `glyph`, `category`, `description`), so the manifests' SVG has no catalog
home. Nothing is lost that the convention has a place for.

## ⚠ `requires` is `[]` on both, and that is authored, not inferred

Both source manifests carry `"requires": []` — §5.1's list, declaring **no code
capability**. Read this if the value surprises you:

`CatalogVocabulary::of` derives *"can this catalog say `wasm`/`worker` at all"*
from whether any entry declares one **true**, so a publisher whose apps
genuinely need none can never demonstrate the vocabulary, and before
2026-11-06 every release such a publisher cut was **widened to
`requires: ["wasm","worker"]`** by the dated legacy cutover. The mint's own note
said *"the fix is a `requires` in the source manifest"* and **nothing read
one** — the only escape was to claim a capability you do not need.

⇒ `SourceDeclarations::requires` now reads it, an authored list outranks both
the deployed entry and the vocabulary, and `[]` is the load-bearing value: an
**absent** `requires` still gets the dated widening (so `entity-apps`' corpus,
which authors none, is untouched and `B-55` does not recur), while an **empty
array** is *declared, and the answer is none*. Gated in
`src/domain/apps/mint.rs::tests` — the authoritative arm, the absent/`null` regression
guard, and the refusal arm.

⚠ **`notepad` carries `save_format: 0`**, which means *the publisher named no
save format*, not *format zero*. §2.1 has one place for it and the deployed
`saves: true` names none. A host **[MUST NOT]** act on the number either way.

---

## Regenerating

```sh
make app-exchange-vectors
```

Wipes `published/`, re-publishes from `source/`, carries this README back across
(the regeneration deletes the directory it lives in), and rewrites
`SHA256SUMS`. It refuses on a dirty tree, by `make site`'s own rule — a
published tree built from a dirty checkout names a commit whose bytes nobody can
reproduce.

**The digests live in `SHA256SUMS` and nowhere else.** Deliberately: a
hand-copied table in prose is a second comparand, and this repo has already had
a near-miss where its own recorded *signature* digests, read as *entry* digests,
looked like disagreement with this very counterpart. One home per fact.

### ✅ Nothing moves any more — `K-3` landed, and the carve-out is retired

⭐ **Every byte of this corpus is now stable across regenerations, so ANY diff
means the emitter changed.** That is what `SHA256SUMS` was committed to be able
to say, and until 2026-11-11 it could not.

**What it used to say, kept because a reader of the git history will meet it:**
`system/peer/published-root` and its signature moved on **every single run**, and
the two content blobs they hash to were renamed with them — so a diff could not
distinguish *the emitter changed* from *the clock ticked*. The cause was
`entity-core-rust` `K-3` (filed 2026-09-09): `PublishedRoot::publish` stamped
`published_at: now_ms()` **read inside the function**, and
`publish_root_with_prefix` took a prefix and no instant, so a Rust publisher had
no seam for the publish instant at all. `entity-core-go` always exposed one
(`publish.Opts.At` → `mintSignedRoot`), which is why a deterministic corpus of
**theirs** was vendorable into our tree and one of ours was not vendorable into
theirs.

**The fix, in both trees:** `entity-core-rust` added
`Peer::publish_root_with_prefix_at(root, prefix, published_at)`; we plumbed it as
`publish --published-at=<unix-ms>` → `RootProjector::with_published_at`, and
`make app-exchange-vectors` pins `AX_VECTORS_AT`. One key + one binding set + one
instant give one head, because `seq` and `predecessor` come from the prior head
and Ed25519 signing is deterministic.

⇒ **the one-off regeneration on 2026-11-11 moved those four paths a last time**
(wall clock → the pinned instant) and 17 of 21 files were byte-identical through
it. From here, zero.

⛔ **The instant must stay a PAST one.** `EXTENSION-TREE` §3.3a reads
`published_at` as a signed *"no earlier than T"*: a past instant keeps that claim
true, a future one makes it false, and **nothing validates it** — so the lie
would be ours. `AX_VECTORS_AT` is part of this fixture's identity, like its seed;
moving it rewrites four files for no reason.

⚠ **And it is still not a cross-impl lever.** The comparand between
implementations remains the **trie root**, which has no clock in it by
construction (§3.2 determinism rule 3: *"No timestamp — a snapshot is pure
structural data"*). This makes **our** head reproducible run-to-run; it says
nothing about anyone else's. `G-PIN-4`'s trap note stands
(`src/content_site/crossimpl_reproducible_publish.rs`).

## The gate

`src/domain/apps/exchange_fixture.rs` reads the committed tree and asserts the
structural invariants — one catalog, two releases, the authored `requires`, R13
attribution, the payload resolving by hash, and the chip fold over the
publisher's own `category` values. It is clock-immune by construction, so it is
the regression gate and `SHA256SUMS` is the drift detector.
