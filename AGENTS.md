# entity-browser-rust (DOM/WASM) — AGENTS.md

Read **AGENTS-STANDARD.md** first. This file adds entity-browser-rust specifics.

## Overview

DOM-primary Rust/WASM application for entity-core: a window-manager / UI shell
over the entity tree, rendered as HTML DOM in the browser and in a **Tauri**
desktop WebView. Cargo package is `entity-browser-rust`. HTML DOM is the
**only** render path — the legacy native/egui renderer is gone, `EntityApp` is
wasm-only, and plain `cargo build` produces a deprecation stub.

### The public surface — what a version promises

**IN: what somebody else's work is built against.** The `entity-browser` CLI — its
verbs, flags, exit codes and refusals; the `make` verbs; and every format this repo
reads or writes **for another party**: the `--ingest` / `--ingest-feed` / `--gather`
source layouts, `/entity-deployment.json`, `/builds.json`, the published tree a
consumer fetches over HTTP (its paths and the entity type tags in it), the durable
tree shapes a returning profile is read back from (`app/entity-browser/…`,
`app/state/*`), and the `?`-query affordances an operator is told to type
(`?build=`, `?systemrecovery=`, `?worker=`).

**OUT: every Rust symbol in this crate.** Nothing depends on `entity-browser-rust`
as a library — it has no external consumer and no published crate — so the module
layout, the window models, the DOM structure, `tests/`, `tools/` and the e2e
harness move freely and never make a release breaking. The SDK is not ours either;
it lives upstream in `entity-core-rust` and versions on its line, not this one.

**So "breaking" here means:** an invocation, a deployment document, an authored
source directory, a published tree or a stored profile that worked at the last
version and does not now.

## How we work here — Disciplines & Doctrines · tier **FULL**

This repo runs the entity-OS **Disciplines & Doctrines** methodology at the **Full** tier —
how a complex, non-deterministic runtime (the browser/WASM substrate, far from the spec) is
held where conformance alone can't. The framework is `METHODOLOGY.md` (injected, identical
everywhere); this repo's charter below carries the local grounding, and **it is one of the two
worked instances the framework was reconciled from** — D1–D11 there are the universal set,
D12–D16 here are ours, earned on our own bugs.
- **Disciplines** (invariants — the *what*):
  `docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md` —
  D1–D16 and D19–D21 ratified, plus **D23** (no unbounded network await on the boot path)
  **D24** (any durable copy of someone else's bytes is a cache and needs a currency trigger)
  **D25** (a refreshable value carries who set it; a heuristic on the value is not
  provenance — on the ladder's **early-promotion terms**, so it is removed if unearned
  within a release cycle)
  **D26** (a rig may not hand the product a premise that expired: a fixture that pins a
  clock pins its validity window too, and writes the expiry where a person will see it)
  and **D27** (a synchronous read of shared state is a read of a SUBSCRIPTION; coverage
  belongs to the live subscription set, not to the surface reading — *"it works when I try
  it"* is the symptom, because the usual reason is that **another window** subscribed the
  prefix. ⚠ The converse is half the rule: an uncovered read is **not** automatically a
  defect); candidates at D17, D18, D22. **Every entry carries its own ratification terms,
  enforcement points and converse — read the entry, never this line.** The per-diff review
  questions (nine + 5b), anti-pattern catalog AP1–AP86 (AP54–AP56 here; AP57–AP86 in the
  charter — **AP74**: a cutover's new shape must express every old declaration
  **and what the HOST derived from them**; **AP75**: slicing a `&str` at a *computed* offset panics
  on the first multi-byte char; **AP76**: a capability is denied only when EVERY mechanism
  delivering it is; **AP77**: a check keyed on an IDENTIFIER goes blind when it moves and prints
  like a clean run — derive the population; **AP78**: adding a dimension to a cached thing — count
  the keys that cover it; **AP79**: a pure decision inside an arm `cfg` is one no native gate
  covers — move the code, not the test; **AP80**: a distinction carried in DATA is enforced only
  where it is READ, so its two *writers* are interchangeable and a fixture names the wrong party;
  **AP81**: a disclosure surface shows what the host GRANTED, never what the publisher DECLARED;
  **AP82**: N parallel booleans for one fact — take the FACT, or a swapped pair compiles and no
  gate sees it; **AP83**: a surface that COUNTS and one that SHOWS must agree, and building the
  first is how you learn the second was wrong; **AP84**: a hierarchy derived from an IDENTIFIER's
  structure shows the system's addressing and calls it a person's folders; a row wanting it as
  STORAGE reads as done; **AP85**: a count is only as good as the READ that produced it — a read
  blind on one arm reports the subject as broken, and a control on the write path does not cover
  it; **AP86**: a fixture that adds rows moves every COMPUTED default after it,
  in other tests too — make it opt-in at the navigation that needs it; **AP87**: a one-sentence ask
  with TWO hypotheses in it gets routed as the wrong one — if either is a defect of OURS, run the
  reading that separates them first, and put a cross-arm fact in the memory file, not only at the
  call site that earned it).
- **Doctrines** (Feature/Audit procedures — the *how*):
  `docs/architecture/specs/DOCTRINES-BROWSER-SUBSTRATE.md` — open the Feature
  Development Doctrine (F0–F8) for "build X", the Audit Doctrine (A0–A12) for "Y is broken".
- **Substrate model** (ground truth — read before any leak / freeze / lifetime / persistence
  work): `docs/architecture/specs/MODEL-BROWSER-WASM-RUNTIME.md`.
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
make lint          # Clippy + the UI/i18n/boot-fetch/tree-hygiene/agents-size linters
make wasm          # WASM debug → dist/   ← MANDATORY after every change
make wasm-release  # WASM release → dist/ (opt-level=z + LTO + wasm-opt -Oz)
make serve         # serve dist/ on :8081 (plain browser, no Tauri). Every serve target
                   # goes through `tools/cors-serve.py`, never `python3 -m http.server`
make build-serve   # build OPTIMIZED release THEN serve :8081 (serve does NOT rebuild)
make pair-serve    # build-serve with THIS machine's signaling node BAKED IN — a browser
                   # that merely loads http://<this-ip>:8081 is already paired
make tauri-run     # build WASM + Tauri, launch with stdout logs (active desktop path)
make host-run      # build in the container, run the binary natively (needs webkit2gtk)
make e2e-grid      # FRESH Selenium node, correctly configured (shm 2g). Run this FIRST.
make e2e-worker    # Worker-mode E2E, headless Firefox; Selenium :4444, serves :8092
make e2e-phases    # list the e2e test names + phase labels the filters accept
make noscript-check # the apex as a NO-JS agent sees it (crawler/text browser). Needs the
                   # same Selenium grid — do NOT run it beside e2e-worker
make csp-probe     # is an app frame's network policy ENFORCED? Two engines + a CONTROL arm
                   # (an unpoliced frame must reach the ungranted origin, or the run is
                   # INCONCLUSIVE=2). Needs the grid; never beside e2e-worker.
make e2e-webrtc-*  # ELEVEN two-browser §6.5 targets, one per leg. Some exit
                   # **2 = INCONCLUSIVE**, which is not a pass. `make help` names them;
                   # the Makefile header says what each PROVES; which one answers your
                   # question: memory/connectivity-webrtc-and-liveness.
make e2e-federation        # publisher, app origin and browser as three separate hosts
make crossimpl-go          # OUR reader vs core-go's LIVE publisher, two hosts
make crossimpl-wb-feed-live # a browser DIALS an entity-workbench-go peer and reads
                   # its LIVE tree — not bytes somebody published. Needs `go` on the host.
                   # ⚠ PIN THE COUNTERPART'S KERNEL: XI_CORE_GO_REF=<ref> — their app's
                   # named ref is HALF a posture (memory/cross-repo-routing-and-claims).
make dist          # RELEASE installers for THIS host → artifacts/ (ADR-0023 Mode 1)
make dist-web      # the browser SPA as a release tarball → artifacts/
make dist-native   # = make dist NATIVE=1 (host toolchain instead of the container)
make dist DIST_OS=windows XWIN_ACCEPT_LICENSE=1   # Windows installer, FROM LINUX
make site          # emit content sites (this was `make publish`; `publish` is reserved)
make site-dist     # the UPLOADABLE production web tree → dist-site/ (SPA + content + apps
                   # + deployment config). `make site` alone is the CONTENT HALF ONLY.
                   # REFUSES on a dirty tree before it builds; CORE_RUST_REF=<ref> pins
                   # the kernel and ALLOW_DIRTY=1 waives only dirt (memory/build-and-release).
make build-pair    # which two commits is this build made of — and is dist/ actually
                   # made of them? **BRACKET EVERY MEASUREMENT CAMPAIGN WITH IT**
                   # (why, and the false regression that earned it: memory/build-and-release).
make registry BIND='--bind=NAME=PEER_ID@ORIGIN'   # publish a NAME REGISTRY + verify it
make federation    # the whole chain locally: N domains + a registry → dist-federation/
```

**Do not quote a test count from this file.** It goes stale in hours, the binary count
moves too, and "the main binary" and "the full suite" are different denominators that
session notes have quoted interchangeably. Re-measure, and say what you measured —
**and with what invocation.** `make e2e-worker` unfiltered scores differently with and
without a display on this host (the Tauri WebView phase is a standing red here, bisected
2026-09-03), so a bare *"unfiltered, 64/0"* is not reproducible and cost a session a
false regression. The headless spelling is `env -u WAYLAND_DISPLAY -u DISPLAY make e2e-worker`.

- **Always run `make wasm` after changes.** Native tests run against the Direct arm and
  the native target; they cannot catch WASM/Worker-only breakage (cfg-gated code, missing
  imports, type inference, arm-split panics).
- **`make test` compiles the e2e suite to NOTHING** — `tests/e2e_worker.rs` is
  `#![cfg(feature = "e2e")]`, so a green `make test` is no evidence that file even parses.

### Build-time knobs

- **Knowledge Base is opt-in** — default builds embed 0 docs. `KB_DOCS_ROOT=..`
  (workspace parent) or `=docs` (this crate); optional `KB_DOCS_MAX_AGE_DAYS` /
  `KB_DOCS_MAX_BYTES`. The build prints the embedded count.
- **`ENTITY_STARTUP_SURFACE`** (`build.rs` → `session_config::boot_default`) bakes the
  cold-boot **surface axis** only: `chrome` (default) / `site` / `window`, with
  `ENTITY_STARTUP_WINDOW_TYPE` naming the type when `surface=window`. A typo fails the
  build; it only seeds the absent-config case (a persisted config always wins on a warm
  boot). The build prints `startup surface: X`. The granular posture (`site_mode`,
  `peer_creation_enabled`, locked kiosk) is a per-domain `/entity-deployment.json`
  concern, **not** a build knob. (`ENTITY_PROFILE` is gone; setting it does nothing.)
- **Never set `KB_DOCS_ROOT` or `ENTITY_STARTUP_SURFACE` for `make e2e-worker`** — the
  e2e expects the default `chrome` cold-boot path and zero embedded docs.

## The earned-lesson ledger — `docs/agents/memory/`

**Earned lessons live in `docs/agents/memory/`, opened by trigger and never read end to end.**

**Enter through [`docs/agents/memory/INDEX.md`](docs/agents/memory/INDEX.md)**, which carries the
counts. Every entry was earned by a shipped bug, a measurement, or a falsified gate; the move was
verbatim and the dates are unchanged.

| open this | when you are about to… |
|---|---|
| [`method-how-we-measure`](docs/agents/memory/method-how-we-measure.md) | write a gate, falsify one, run a scripted edit, or make a claim about code |
| [`boot-and-availability`](docs/agents/memory/boot-and-availability.md) | touch the boot path, `sw.js`, the build-update prompt, or a rollback slot |
| [`recovery-and-diagnostics`](docs/agents/memory/recovery-and-diagnostics.md) | touch System Recovery, the kill switch, the Problems card, or a failure detector |
| [`caching-and-foreign-bytes`](docs/agents/memory/caching-and-foreign-bytes.md) | store, refresh or re-encode bytes somebody else authored |
| [`deployment-ownership-and-succession`](docs/agents/memory/deployment-ownership-and-succession.md) | touch `/entity-deployment.json`, a home site, an origin registry, or a re-key |
| [`windows-state-and-hydration`](docs/agents/memory/windows-state-and-hydration.md) | add a window, persist window state, or read the tree at construction |
| [`peers-arms-and-storage`](docs/agents/memory/peers-arms-and-storage.md) | write across the Direct/Worker split, or encode an entity's `data` |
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
- **Theme via tokens:** use `src/dom/theme.rs` constants (`BTN_PRIMARY`, `INPUT`,
  …), never inline style strings; reference colors as `var(--token, #literal)`,
  never raw hex (tokens in `src/theme_tokens.rs`). Authoritative:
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
- **Change detection is subscription-driven** (`WindowWatch` wraps
  `ctx.store().subscribe`) — don't poll or hash.
- **Tree paths are fully qualified** `/{peer_id}/...` (leading slash) — never
  strip `peer_id`; the qualified path *is* the data model.
- **Reuse before abstraction:** parameterize/filter an existing view before
  extracting a shared component.

## Project structure (key `src/`)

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
- `file_kinds.rs` + `user_files.rs` + `kept_files.rs` — the File Manager's model. **Its *private* vs *shared* is a
  second permission system (AP57)** — three types with one body, three content namespaces, sharing by copy — and is
  being unwound onto grants (`BACKLOG.md` B-9, `AUDIT-2026-09-14-d-…`). Do not add a type, a namespace or a prefix to
  decide who may read a file.
- `boot_diagnostics.rs` — the routing mirror (`entity_routing_mirror` in localStorage): what
  publisher this profile is pointed at, when, and by which build. **A contract with the L1
  recovery console in `index.html`, checked by no compiler — grep both together.** It exists
  because the authoritative value is a CBOR entity in the tree and the BIOS cannot decode one
  by design. Rewritten every boot; nothing branches on it; no secrets.
- `frame_wedge.rs` — the `FRAME SKIP` wedge reporter: the app running but not painting. Pure
  decision here, record + banner in `index.html` (`__ENTITY_REPORT_WEDGE__`, `entity_last_wedge`).
  **A second uncompiled two-file contract — grep both together**, like the routing mirror above.
- `parcel.rs` + `desk.rs` — the windowing model: slots, and who is in them. Pure.
- `window_watch.rs`, `dom/theme.rs`, `theme_tokens.rs`, `session_config.rs`.
- `src-tauri/` — Tauri desktop backend. `tools/e2e/` + `tests/e2e_worker.rs` — Worker E2E.
- `docs/architecture/{specs,guides,reviews}/`, `docs/plans/`, `docs/archive/`
  (read `docs/archive/INDEX.md` for swept history, not a session diary).

## Boundaries — do NOT modify

- **No SDK-tier code in this repo.** `EntitySDK`, `PeerContext`, `PeerManager`,
  `register_handler`, the `subscription` primitives live in the `entity-sdk`
  crate at `../entity-core-rust/bindings/sdk/`. This app is a *consumer* (the
  Godot binding consumes the same crate); SDK changes belong upstream so both
  benefit. Likewise `entity-shell` lives at `../entity-core-rust/bindings/shell/`.
- **Don't bake app conventions into the SDK** — path namespaces
  (`app/entity-browser/...`), on-disk persistence locations, renderer/runtime
  types stay here (`app_paths.rs`, `persistence.rs`). Don't add app-tier state
  fields to `PeerManager` or any SDK type.
- `bindings/*` (sdk / shell / worker-proxy) in entity-core-rust **is ours to fix**;
  only `core/*` is the kernel. The arm-split + subscription wiring are ours.
- **Upstream architecture docs win on overlap** — when an internal doc disagrees
  with `../entity-core-architecture/...` specs/guides, the architecture docs are
  authoritative. The `PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` is the
  authoritative arm model (prose arch docs on that topic are stale).
- **Current storage model is main-thread IDB-default** (Worker + OPFS is opt-in
  via `?worker=1`). Treat the old "Worker is the durable default / Direct is
  ephemeral" framing as superseded — don't re-derive from it.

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
`entity-core-papers`, `entity-apps`. **They are the delivery** — arch reconciles against the tracker,
not against a directory listing, so an ask that is open and unanswered needs no re-send. Four
sections (Open — asks · Corrections we owe them · Filed, nothing owed back to us · Closed), **stable
ids that are never renumbered**, one sentence per ask naming what must be *decided*.
Per `SEAT-CLEANUP-INSTRUCTIONS-2026-09-09` (arch's tree).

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

**New packets go to `docs/outbox/`** — packets we have SENT, and nothing else; archived to
`docs/archive/outbox/` once acknowledged. The 132 `ROUTING-*` files still under `docs/status/`
predate that split and stay where they are.
`docs/outbox/ROUTING-<date>-<letter>-<recipient>-<slug>.md`, opening with `**To:**`
/ `**From:**` / `**cc:**` **each on its own line**, `To:` naming **repositories** (never a person or
a nickname), `cc:` meaning *you are not on the hook*. Never reuse a letter within a day.
**Cite a packet by its FULL stem** — `<date>-<letter>` is unique to one repo on one day, which is
not unique, and three ids in this ecosystem already reach three different packets each. Existing
documents stay where they are; this applies going forward.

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
