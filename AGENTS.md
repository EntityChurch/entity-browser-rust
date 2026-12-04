# entity-browser-rust (DOM/WASM) — AGENTS.md

Read **AGENTS-STANDARD.md** first. This file adds entity-browser-rust specifics.

## Overview

DOM-primary Rust/WASM application for entity-core: a window-manager / UI shell over the entity
tree, rendered as HTML DOM in the browser and in a **Tauri** desktop WebView. Cargo package is
`entity-browser-rust`. HTML DOM is the **only** render path — the legacy native/egui renderer is
gone, `EntityApp` is wasm-only, and plain `cargo build` produces a deprecation stub.

### The public surface — what a version promises

**IN: what somebody else's work is built against.** The `entity-browser` CLI — its
verbs, flags, exit codes and refusals; the `make` verbs; and every format this repo
reads or writes **for another party**: the `--ingest` / `--ingest-feed` / `--gather`
source layouts, `/entity-deployment.json`, `/builds.json`, the published tree a
consumer fetches over HTTP (its paths and the entity type tags in it), the durable
tree shapes a returning profile is read back from (`app/entity-browser/…`,
`app/state/*`), and the `?`-query affordances an operator is told to type
(`?build=`, `?systemrecovery=`, `?worker=`).

**OUT: every Rust symbol in this crate.** Nothing depends on this crate as a library — no external
consumer, no published crate — so the module layout, window models, DOM structure, `tests/`,
`tools/` and the e2e harness move freely and never make a release breaking. The SDK versions on
`entity-core-rust`'s line, not ours.

**So "breaking" here means:** an invocation, a deployment document, an authored source directory, a
published tree or a stored profile that worked at the last version and does not now.

## How we work here — Disciplines & Doctrines · tier **FULL**

This repo runs the entity-OS **Disciplines & Doctrines** methodology at the **Full** tier —
how a complex, non-deterministic runtime (the browser/WASM substrate, far from the spec) is
held where conformance alone can't. The framework is `METHODOLOGY.md` (injected, identical
everywhere); this repo's charter below carries the local grounding, and **it is one of the two
worked instances the framework was reconciled from** — D1–D11 there are the universal set,
D12–D16 here are ours, earned on our own bugs.
- **Disciplines** (invariants — the *what*):
  `docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md` —
  D1–D16 and D19–D21 ratified, plus **D23** boot-path network await · **D24** a durable copy of
  foreign bytes is a cache · **D25** a refreshable value carries who set it (**early-promotion
  terms** — removed if unearned within a release cycle) · **D26** a rig may not hand the product an
  expired premise · **D27** a sync read of shared state is a read of a SUBSCRIPTION; candidates at
  D17, D18, D22. ⛔ **These are NAMES. Every entry carries its own ratification terms, enforcement
  points and converse — read the entry, never this line**, and the converse is half of several of
  them (D27's: an uncovered read is **not** automatically a defect). The per-diff review
  questions (**nine + 5b, and candidate 10: NAME THE OPERATION this verb is**), anti-pattern
  catalog **AP1–AP96** (AP57+ in the charter; AP54–AP56 only in `memory/` entries). ⛔ **One-liners for them lived
  here and were removed 2026-11-10** — tier-0 names triggers and does not carry content, and a
  one-liner was being cited in place of the entry. **Grep the charter for `AP<n>`.** The four that
  bite at design time: **AP77** derive the population · **AP82** take the FACT · **AP83** COUNTS
  and SHOWS must agree · **AP94** *end to end* from a GATE is about the module.
- **Doctrines** (Feature/Audit procedures — the *how*):
  `docs/architecture/specs/DOCTRINES-BROWSER-SUBSTRATE.md` — open the Feature
  Development Doctrine (F0–F8) for "build X", the Audit Doctrine (A0–A12) for "Y is broken".
- **Substrate model** (ground truth — read before any leak / freeze / lifetime / persistence
  work): `docs/architecture/specs/MODEL-BROWSER-WASM-RUNTIME.md`.
- **Reactive data-flow model** (ground truth — read before a surface that WRITES and then shows,
  answers or decides): `docs/architecture/specs/MODEL-REACTIVE-DATA-FLOW.md`. Kept before seen ·
  what converges and what cannot · the four facts · the scope as the unit of change.
- **Stakeholder / ownership model** (ground truth — read before any rule about *who owns a piece
  of state*, what may be refreshed from a remote source, or what a cutover, a rollback or a
  deployment may decide on a visitor's behalf):
  `docs/architecture/specs/MODEL-STAKEHOLDERS-AND-OWNERSHIP.md`. Three **positional** roles
  (vendor / deployer / end user — one party often holds all three, which is how they collapse in
  analysis); **two** partitions, only one of which exists; and the fact that the
  deployer↔end-user line is **configured per deployment**, so an ownership table is the default
  when a deployment says nothing, never the model. Four separate design threads each drew this
  line differently before it was written down.
- **The SIGNALING/NETWORK buildout** (this repo as the **browser leg** of `ROADMAP-EXTENSIONS`
  Stage B — every connectivity change we made, tracked to the spec section it answers, plus
  the open items and the gates not yet run):
  `docs/architecture/reviews/BUILDOUT-SIGNALING-AND-NETWORK-EXTENSIONS.md`. Read it before
  touching signaling, `§10.3`, transport profiles, or liveness — and **add to it** when a
  connectivity change produces a spec finding, so the finding does not end up as folklore in
  a handoff. Spec sections are cited, not restated; arch wins on all of them.

Session start: read the charter → the model. Task start: open the matching doctrine. Every
feature/audit ends by feeding its lessons back into the disciplines — the ratchet (*a feature
must make us stronger, not weaker*).

## Setup / environment

- **Rust only** — `cargo` + Tauri; **no Node/npm** anywhere in the toolchain.
- WASM toolchain (trunk-style build into `dist/`) for the browser/WebView target;
  `src-tauri/` is the native desktop backend (Rust over IPC).
- Build is `make` over **podman** (see AGENTS-STANDARD). `make e2e-worker` needs a
  Selenium node — **`make e2e-grid` stands up a correct fresh one**; `:4444` is shared
  with other seats, so read `tools/e2e/README.md` and `memory/testing-and-the-gates`.
- **Host needs only `make` + `podman`** — every target MUST run in the image, the desktop
  GUI included. The one thing the host supplies that a container cannot is **a display**
  (Wayland or X11) for `make tauri-run`; `make host-run` is the run-native alternative and
  wants one GUI runtime lib. Why each target is containerized the way it is, which three
  podman flags are load-bearing and what breaks without them, and where a file-transfer
  share actually lands on disk: **`docs/agents/memory/containers-and-the-host.md`**.

## Build & test

```bash
make test          # native unit/integration suite, all test binaries
make test-tauri    # the src-tauri backend suite (workspace-excluded from `make test`)
make lint          # Clippy + UI/i18n/boot-fetch/tree-hygiene/agents-size/structure linters
make wasm          # WASM debug → dist/   ← MANDATORY after every change
make build-pair    # which two commits is this build made of — is dist/ made of them?
                   # **BRACKET EVERY MEASUREMENT CAMPAIGN** (memory/build-and-release)
make serve         # dist/ on :8480 — every serve target goes through
                   # `tools/cors-serve.py`, never `python3 -m http.server`
make tauri-run     # build WASM + Tauri, launch with stdout logs (active desktop path)
make e2e-grid      # FRESH Selenium node, correctly configured. Run this FIRST
make e2e-worker    # Worker-mode E2E, headless Firefox; Selenium :4444, serves :8092
make e2e-phases    # list the e2e test names + phase labels the filters accept
make preview SCENARIO=federated  # a whole deployment, served + checked (B-132)
```

⭐ **`make help` for the rest** — release/`dist`, `site`, the `e2e-webrtc-*` legs, `csp-probe`,
`noscript-check`, `crossimpl-*`, `registry`, `federation`, `pair-serve`, and the knobs each takes.
**The Makefile is the only complete list** (`grep -E '^[a-z][a-z0-9_-]*:' Makefile` ⇒ 97 targets,
against `make help`'s ~40 — hand-maintained, drifts, `AP77`). ⛔ **Not `guides/TOOLS.md`**: declared
*"every make target"*, covers **none** of nine checked (2026-11-10) — `B-115`. ⚠ Some e2e targets
exit **2 = INCONCLUSIVE**, not a pass, and `crossimpl-wb-feed-live` needs `XI_CORE_GO_REF` pinned —
`memory/connectivity-webrtc-and-liveness`, `memory/cross-repo-routing-and-claims`.

⛔ **Do not quote a test count from this file, and never quote one without its invocation** — the
denominators drift, and `make e2e-worker` scores differently with and without a display on this host.
**Re-measure, and say what you measured with.** Why, and the headless spelling:
[`memory/testing-and-the-gates`](docs/agents/memory/testing-and-the-gates.md).

- **Always run `make wasm` after changes.** Native tests run against the Direct arm and
  the native target; they cannot catch WASM/Worker-only breakage (cfg-gated code, missing
  imports, type inference, arm-split panics).
- **`make test` compiles the e2e suite to NOTHING** — `tests/e2e_worker.rs` is
  `#![cfg(feature = "e2e")]`, so a green `make test` is no evidence that file even parses.

### Build-time knobs

- **Knowledge Base is opt-in** — default builds embed 0 docs. `KB_DOCS_ROOT=..` (workspace parent)
  or `=docs`; optional `KB_DOCS_MAX_AGE_DAYS` / `KB_DOCS_MAX_BYTES`. The build prints the count.
- **`ENTITY_STARTUP_SURFACE`** (`build.rs` → `session_config::boot_default`) bakes the cold-boot
  **surface axis** only: `chrome` (default) / `site` / `window` (+ `ENTITY_STARTUP_WINDOW_TYPE`). A
  typo fails the build; it seeds only the absent-config case, so a persisted config wins on a warm
  boot. The granular posture (`site_mode`, `peer_creation_enabled`, locked kiosk) is a per-domain
  `/entity-deployment.json` concern, **not** a build knob. (`ENTITY_PROFILE` is gone and does
  nothing.)
- **Never set either for `make e2e-worker`** — it expects `chrome` and zero embedded docs.

## The earned-lesson ledger — `docs/agents/memory/`

**Earned lessons live in `docs/agents/memory/`, opened by trigger and never read end to end.**

**Enter through [`docs/agents/memory/INDEX.md`](docs/agents/memory/INDEX.md)**, which carries the
counts. Every entry was earned by a shipped bug, a measurement, or a falsified gate; the move was
verbatim and the dates are unchanged.

| open this | when you are about to… |
|---|---|
| [`substrate-ops-and-the-sdk`](docs/agents/memory/substrate-ops-and-the-sdk.md) | **design a mechanism, or claim the substrate lacks one** |
| [`method-how-we-measure`](docs/agents/memory/method-how-we-measure.md) | write a gate, falsify one, run a scripted edit, or make a claim about code |
| [`boot-and-availability`](docs/agents/memory/boot-and-availability.md) | touch the boot path, `sw.js`, the build-update prompt, or a rollback slot |
| [`recovery-and-diagnostics`](docs/agents/memory/recovery-and-diagnostics.md) | touch System Recovery, the kill switch, the Problems card, or a failure detector |
| [`caching-and-foreign-bytes`](docs/agents/memory/caching-and-foreign-bytes.md) | store, refresh or re-encode bytes somebody else authored |
| [`deployment-ownership-and-succession`](docs/agents/memory/deployment-ownership-and-succession.md) | touch `/entity-deployment.json`, a home site, an origin registry, or a re-key |
| [`windows-state-and-hydration`](docs/agents/memory/windows-state-and-hydration.md) | add a window, persist window state, or read the tree at construction |
| [`peers-arms-and-storage`](docs/agents/memory/peers-arms-and-storage.md) | write across the Direct/Worker split, **author or read a cross-peer GRANT**, or encode an entity's `data` |
| [`connectivity-webrtc-and-liveness`](docs/agents/memory/connectivity-webrtc-and-liveness.md) | touch signaling, WebRTC establishment, keepalive or peer liveness |
| [`desktop-tauri`](docs/agents/memory/desktop-tauri.md) | change the desktop shell, its app server, or a service default |
| [`containers-and-the-host`](docs/agents/memory/containers-and-the-host.md) | change a `make` target's containerization, a serve path, or a host requirement |
| [`publishing-and-the-axes`](docs/agents/memory/publishing-and-the-axes.md) | change `publish`, an axis, the clean, `--verify`, or a signed root |
| [`content-sites`](docs/agents/memory/content-sites.md) | change the site vocabulary, an asset payload, or a stored wire shape |
| [`cross-impl-and-vocabulary`](docs/agents/memory/cross-impl-and-vocabulary.md) | compare bytes with another implementation, or mint a type tag |
| [`feed-and-the-social-tier`](docs/agents/memory/feed-and-the-social-tier.md) | touch the feed — reading, composing, mirroring, or the browse list |
| [`cross-repo-routing-and-claims`](docs/agents/memory/cross-repo-routing-and-claims.md) | state the status of another repo, or route a measurement to one |
| [`build-and-release`](docs/agents/memory/build-and-release.md) | touch the build pair, cache headers, the fleet probe, or a release artifact |
| [`testing-and-the-gates`](docs/agents/memory/testing-and-the-gates.md) | add a gate, run the e2e suite, or explain a red |

⚠ **A new lesson goes to the area file that matches it, never back to this one.** If none
fits, say so in the handoff — and if a second session says the same, that is the evidence for a
new area file, not for an appendix here.

## Code style & conventions

- **DOM-only:** to add/modify a window, implement `render_dom()` — there is no
  canvas path.
- **DOM events go through `DomCtx` helpers** (`on_window_event`, `on_select_change`,
  `on_action`, `listen`). **Never `Closure::forget()`** — it leaks permanently;
  closures live in `DomCtx.closures` and are freed on each rebuild.
- **Theme via tokens:** use `src/shell/dom/theme.rs` constants (`BTN_PRIMARY`, `INPUT`,
  …), never inline style strings; reference colors as `var(--token, #literal)`,
  never raw hex (tokens in `src/base/theme_tokens.rs`). Authoritative:
  `REFERENCE-THEMING.md`.
- **UI atoms via `dom/components.rs`** (`button`/`button_action`, `text_input`
  (draft-tracked — typing survives rebuilds), `select`, `field`, plus
  card/table/chips/states) — never raw `create_element("button"|"input"|…)` in a
  view. Gate: `tools/ui-lint.sh` in `make lint` (baseline-ratcheted; migrations
  lower `tools/ui-lint-baseline.txt` in the same commit). Any new/changed window
  surface closes against **S1–S8** (`REFERENCE-UI-DESIGN.md` §2, Doctrine F5.5).
- **State lives in the entity tree, not Rust struct fields** — window structs
  hold only `window_id` + `peer_id`; the tree is the single source of truth.
  Don't build parallel data structures.
- **Make the access boundary visible:** `ctx.store()` (L0 sync) or `ctx.get()/.put()`
  (L1 dispatched); every `store()` is a visible security opt-out. Don't call
  `peer.tree().get()`, `peer.location_index()`, `peer.shared()` at runtime.
  ⛔ **Operator, 11-18: the STRUCTURE enforces this, not memory** — standard ops respect
  capabilities by construction; the owner road is an explicit, gated handle (`B-163`–`B-166`).
- **Change detection is subscription-driven** (`WindowWatch` wraps
  `ctx.store().subscribe`) — don't poll or hash.
- **Tree paths are fully qualified** `/{peer_id}/...` (leading slash) — never
  strip `peer_id`; the qualified path *is* the data model.
- **Reuse before abstraction:** parameterize/filter an existing view before
  extracting a shared component.

## Project structure (key `src/`; a module sits in its part's dir — `tools/part-map.py`)

- `peers.rs` — app-layer `Peers` multi-SDK router (`Direct(PeerManager) |
  Worker(WorkerPeerStore)`); per-peer ops route via `sdk_for(peer_id)`.
- `window_registry.rs` — single source for the window roster (`standard_window_types`).
- `app_paths.rs` — path conventions (`window_state_path`, `settings_path`);
  namespace `app/entity-browser/...`.
- `persistence.rs` — app-side persistence I/O (`load_persisted`, primary SDK).
- `storage_durability.rs` — ephemeral-fallback "not saved" banner logic.
- `writer_handle.rs` — `WriterHandle`, the arm-branching abstraction for app-tier writers.
- `dispatch_handle.rs` — `DispatchHandle`, its awaited twin for multi-step spawned flows.
- `reach_keeper.rs` — standing intent to be reachable to a met peer; the §6.5 mutual-attempt half.
- `file_offer.rs` — the browser as the **serving** side of a file transfer
  (`system/content` + an offer manifest); shell verbs `offer`/`offers`/`pull`.
- ⭐ `person_files.rs` — **the person's files at the convention's address** (`APP-CONVENTION-FILES`:
  `files/{id}/` + `.folder`, `B-106`). The records, the id, F-2/F-3/F-4/F-8. Written BESIDE the two
  below; nothing is migrated yet.
- ⭐ `folder_sync.rs` — **keep a shared folder on this peer** (`B-122`): `pull` + a byte pass; *kept* only off the bytes.
- `file_kinds.rs` + `user_files.rs` + `kept_files.rs` — the File Manager's legacy model. **Its
  *private* vs *shared* is a second permission system (AP57)** — three types with one body, three
  content namespaces, sharing by copy — being unwound onto grants (`B-9`, `AUDIT-2026-09-14-d-…`).
  Do not add a type, a namespace or a prefix to decide who may read a file.
- `feed_disclosure.rs` — *is my feed public* (`B-110`): derived from the share set, never a second
  boolean, with a one-shot marker so a default cannot overrule the person.
- `device_authorizations.rs` — *is a device waiting to be authorized* (`B-107`, `AP92`): app-wide,
  not a window's render, with its own subscription.
- ⛔ `boot_diagnostics.rs` (the routing mirror, `entity_routing_mirror`) and `frame_wedge.rs` (the
  `FRAME SKIP` reporter) — **two contracts with the L1 recovery console in `index.html` that no
  compiler checks. Grep both files together before touching either.** Each module's own doc carries
  why it exists and what the BIOS can and cannot decode.
- `parcel.rs` + `desk.rs` — the windowing model: slots, and who is in them. Pure.
- `window_watch.rs`, `dom/theme.rs`, `theme_tokens.rs`, `session_config.rs`.
- `src-tauri/` — Tauri desktop backend. `tools/e2e/` + `tests/e2e_worker.rs` — Worker E2E.
- `docs/architecture/{specs,guides,reviews}/`, `docs/plans/`, `docs/archive/`
  (read `docs/archive/INDEX.md` for swept history, not a session diary).

## ⛔ Where the lines are — what is OURS, what is the kernel's

**Read this before `## Boundaries`, and do not read either as *stay away from the SDK*.** That
misreading cost a session (`AUDIT-2026-11-10-e`): *"No SDK-tier code in this repo"* says **write
SDK code in `entity-core-rust`, not here.** It never said *do not use the SDK* — the SDK and the
extension ops are the **first** thing to read when building anything.

| | |
|---|---|
| ⭐ **`bindings/*` — the SDK** (`sdk` · `shell` · `worker-proxy` · `ffi` · `godot`) | **OURS. We are primarily responsible for it** — the operator, 2026-11-10: *"we are the ones who manage the SDK … we moved the SDK into entity-core-rust, but we're primarily the ones responsible for it."* It lives in their tree because the crate ships from there and **Godot consumes it too**, not because it is theirs. The arm-split and the subscription wiring are ours outright |
| **`core/*` — the kernel** | **theirs**, and the spec governs it. A kernel defect is a `K-` row and a packet, never a local fix |
| **`extensions/*`** | theirs to implement; **their ops are the parts we build with**, and arch's specs govern them |
| **this repo** | the app tier and the veneer — windows, DOM, places, copy, app conventions (`app/entity-browser/…`) |

**How a core-rust change lands.** ⛔⛔ **We write and commit `bindings/*` only** (operator, 2026-11-17,
after B-153 put ~10k lines of our design into their `core/store` and kernel). It goes in their tree,
gated by THEIR `make lint`/`make test`, in `git -C` form, pushed to **`origin` ONLY** (never
`github`/`pub`/`codeberg`). **`core/*` and `extensions/*` we neither edit nor design: no small fix,
no trait, no signature.** We send core-rust the requirement and the measurement. They design it, and
arch rules the contract. The 11-11 *"small fix is ours"* licence is scoped to `bindings/*`.

⇒ **So when something is missing the question is never *may we* — it is *where does it go*:** an
**op** is the kernel's (packet) · a **wrapper or param builder** is **ours** (patch + route) · a
**convention** is arch's (proposal) · a **window** is ours outright.

## Boundaries — do NOT modify

- **No SDK-tier code in THIS repo** — it goes to `../entity-core-rust/bindings/sdk/`, which the
  table above says is **ours, just not here**. `EntitySDK`, `PeerContext`, `PeerManager`,
  `register_handler` and the `subscription` primitives live there, and Godot consumes the same
  crate, so a change there serves both. Likewise `entity-shell` at `bindings/shell/`.
- **Don't bake app conventions into the SDK** — path namespaces (`app/entity-browser/...`),
  persistence locations, renderer/runtime types stay here (`app_paths.rs`, `persistence.rs`). No
  app-tier state fields on `PeerManager` or any SDK type.
- **Upstream architecture docs win on overlap** with an internal doc.
  `PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` is the authoritative arm model (prose arch docs on that
  topic are stale).
- **Storage is main-thread IDB-default**; Worker + OPFS is opt-in via `?worker=1`. The old *"Worker
  is the durable default / Direct is ephemeral"* framing is superseded — don't re-derive from it.

## ⛔⛔ Before you design a mechanism: inventory the substrate

**We run the entity system; we do not re-implement it.** A kernel, **27 extensions** and an SDK
that wraps them are the parts; a product verb is a **composition** of those plus a thin veneer, or
it is a mistake. *Share folder* **is** a capability policy entry over a tree prefix. *Kept on your
other devices* **is** `revision:config` + `revision:pull`.

**The four questions, answered in writing before a design exists** — the operator's, 2026-11-10:
**(1)** an **extension operation**? **(2)** an **SDK wrapper**? **(3)** does the **SDK need
enhancing** (`bindings/*` is ours — patch + measure + route)? **(4)** only then is something
genuinely missing — a **proposal**, not a feature. ⭐ Arch's `GUIDE-APPLICATION-COMPOSITION` §0 is
the same ladder in seven finer steps, and **design happens only at step 7.**

- ⭐ **The procedure and its commands:** `docs/architecture/guides/WORKFLOW-SUBSTRATE-INVENTORY.md`.
- ⛔ **TWO QUESTIONS, TWO AUTHORITIES — never collapse them into one sentence (`A-136`).** *What is
  **specified*** is the extension's own spec manifest — arch's, and `SDK-EXTENSION-OPERATIONS` §14 is
  **derived** from them at 0.12 (`specs/sdk/SDK-OPERATIONS.md` · `guides/GUIDE-SDK-PATTERNS.md` too).
  ⭐ *What can I **dispatch on THIS deployment*** is the live peer's `operations()` **alone**: the
  deployer picks what installs, so no document answers it. Ask it — `composition::supports(bindings,
  binding, op)` over `Peers::discover_handler_bindings_async`. ⛔ **Join on the BINDING PATH, never
  the manifest's `pattern`** (§6.6: advertisement the dispatcher never reads; two handlers differ,
  and `K-21`a was our own join pinned as their defect). **A surface asks for an OPERATION, never an
  extension**, and never infers one from `Cargo.toml`. Both arms answer it since `K-29`
  (`beb1324`). ⛔⛔ **And a probe over what we INSTALLED is silent — not wrong, silent — about what
  EXISTS** ([`memory/method-how-we-measure`](docs/agents/memory/method-how-we-measure.md)).
- ⛔ **Do not conclude absence from `docs/architecture/specs/ENTITY-SDK-API.md`** — ours, 43 KB,
  June, and it says `revision` **once**. STALE-bannered for this reason.
- ⛔ **In a report, never write *we have no X* where X is a composition — write which call is
  missing.** Earned: `revision:pull` ships, is in arch's catalog and in our own `B-103`, and two
  summaries said *"there is no sync"* (`AUDIT-2026-11-10-e`).

## Before you report the state of this repo: `git worktree list`

**This repo has more than one worktree**, and a state claim scoped to one branch is not a
claim about the repo — a mistake made here in both directions.
**Run `git worktree list`, `git branch -a` and `git merge-base --is-ancestor` before
answering "do we have X", and quote what you ran.** Same for sibling repos:
`git log --all -S<symbol>` across every checkout first — a feature on an unmerged branch
reads as a feature nobody built. Both instances:
[`cross-repo-routing-and-claims`](docs/agents/memory/cross-repo-routing-and-claims.md).

## Repo gotchas — read before you touch one of these areas

The load-bearing failure modes live in
**[`docs/architecture/guides/GOTCHAS.md`](docs/architecture/guides/GOTCHAS.md)**, grouped
by area. Every entry there was earned by a shipped bug. Open the section that matches what
you are about to change:

| Area | You are about to… |
|---|---|
| [Windows, DOM & rendering](docs/architecture/guides/GOTCHAS.md#windows-dom--rendering) | add or change a window, touch the frame loop, or call a fallible web API |
| [State, subscriptions & change detection](docs/architecture/guides/GOTCHAS.md#state-subscriptions--change-detection) | read the tree from a new surface, or add anything a render depends on |
| [Peers, SDK arms & the WASM substrate](docs/architecture/guides/GOTCHAS.md#peers-sdk-arms--the-wasm-substrate) | write across the Direct/Worker split, or thread a `peer_id` |
| [Connection liveness & reachability](docs/architecture/guides/GOTCHAS.md#connection-liveness--reachability) | show connection state, or record a fact about a remote peer |
| [Connectivity — WebRTC, rendezvous, NAT & relays](docs/architecture/guides/GOTCHAS.md#connectivity--webrtc-rendezvous-nat--relays) | touch signaling, ICE, transport profiles, pairing or the desktop node |
| [Publishing, signed roots & names](docs/architecture/guides/GOTCHAS.md#publishing-signed-roots--names) | change the publish path, the trust chain, or name resolution |
| [Content sites & documents](docs/architecture/guides/GOTCHAS.md#content-sites--documents) | change either content-site renderer, link resolution, or the document sandbox |
| [Apps & embedded programs](docs/architecture/guides/GOTCHAS.md#apps--embedded-programs) | change the app host, the iframe tiers, saves, or the programs surface |
| [File transfer & chat](docs/architecture/guides/GOTCHAS.md#file-transfer--chat) | change offers, the browse cache, or conversation binding |
| [Build, packaging & tree hygiene](docs/architecture/guides/GOTCHAS.md#build-packaging--tree-hygiene) | touch the Makefile, the release path, cache headers, `sw.js`, a boot-path fetch, or `.gitignore` |
| [Testing & the gates](docs/architecture/guides/GOTCHAS.md#testing--the-gates) | add a phase, a budget, or a gate of any kind |
| [The recovery console (L1 BIOS)](docs/architecture/guides/GOTCHAS.md#the-recovery-console-l1-bios) | touch `index.html`'s System Recovery screen, or anything it probes |
| [Localization, copy & the operator surface](docs/architecture/guides/GOTCHAS.md#localization-copy--the-operator-surface) | change a user-facing string, a refusal message, or a CLI output |

**The ratchet applies to that file.** When a feature or an audit teaches something, it
lands there (or here) in the same session, in the section it belongs to — and when you
land something that spends a stated concession, grep for the sentence it retires.

## Routing packets and the per-counterpart trackers

**One tracker per seat we exchange work with, at `docs/status/TRACKER-<their-repo>.md`.** Seven
exist: arch, `entity-core-{rust,go,py}`, `entity-workbench-go`, `<devops-tree>`,
`entity-core-papers`, `entity-apps`. **They are the delivery** — arch reconciles against the
tracker, not a directory listing, so an open unanswered ask needs no re-send. Per
`SEAT-CLEANUP-INSTRUCTIONS-2026-09-09` (arch's tree).

⭐ **`AGENTS-STANDARD.md`'s `## Routing packets` section carries the whole convention** — outbox
path and naming, the addressee block, full-stem citation, the four tracker sections, stable ids,
*filed ≠ routed ≠ answered*, *archived is not delivered*, deliberately-not-sent, and the watermark
protocol. **Read it there; it is tier-0 and already loaded.** What stays below is only what is OURS:

- **An implementation defect in a spec that is already clear is not arch's** — it goes on the
  implementing seat's tracker.
- **Evidence delivery by a named search of *their* tree** for the packet stem or its subject — never
  by our own filename existing.
- **An ask we answer *yes* gets a BACKLOG row in the same commit as the packet.** A `◻ ours` on
  *their* tracker tracks the ask; `BACKLOG.md` schedules the work, and a release scope is assembled
  from the second (`B-63`: two asks answered yes, zero lines changed, no row).

- **Our one local exception to the standard's outbox rule:** the 132 `ROUTING-*` files still
  under `docs/status/` predate the `docs/outbox/` split and **stay where they are**. New packets
  go to `docs/outbox/`; this applies going forward only.

**What a held packet costs, why an ask id is not unique across seats, and the lockfile a path
dep resolved against another seat's uncommitted edit:**
`docs/agents/memory/cross-repo-routing-and-claims.md`.


## Commit & PR

Default branch **`master`**; DCO sign-off required — see AGENTS-STANDARD.

**Push `dev` when you commit — do not ask.** Standing authorization, and it is operational, not
cosmetic: work is read from this tree at a named commit, so an unpushed commit is one nobody else
can fetch. Commit, then `git push origin dev`, in the same breath. The AGENTS-STANDARD floor still
binds — never force-push, never touch the Codeberg mirror, and a *tag* is still a deliberate
release act, never automatic.

**Do not tell the operator what happens after the current milestone.** Sequencing past the thing in
front of us is theirs to decide; ours is to report state, finish the work, and name what is ready.
A "this week / after Friday" split in a status report is the failure mode — report what is done,
what is blocked, and what is next-ready, and stop there.
