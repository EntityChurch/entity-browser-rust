# entity-browser-rust (DOM/WASM) — AGENTS.md

Read **AGENTS-STANDARD.md** first. This file adds entity-browser-rust specifics.

## Overview

DOM-primary Rust/WASM application for entity-core: a window-manager / UI shell over the entity
tree, rendered as HTML DOM in the browser and in a **Tauri** desktop WebView. Cargo package is
`entity-browser-rust`. HTML DOM is the **only** render path — the legacy native/egui renderer is
gone, `EntityApp` is wasm-only, and plain `cargo build` produces a deprecation stub.

⛔ **The desktop IS its core-rust native peer (B)** — disk access, the interconnection point, it governs
the system; Tauri starts it and fronts it. B lives in `backend/`, Tauri-free. **The WebView is a front end,
not the desktop** — no WebRTC on Linux, so people use a real browser and the window to configure B. Nothing
durable may depend on the window (operator 11-12, 11-26; `memory/desktop-tauri`, top entry).

### The public surface — what a version promises

⛔ **What an invocation, a deployment document, an authored source directory, a published tree or a
stored profile promises — and what therefore makes a release BREAKING — is
`docs/RELEASE-READINESS.md` §2's *The public surface*.** Read it before changing a CLI verb, a
`make` verb, a `/entity-deployment.json` key, `/builds.json`, a published path or type tag, a
durable `app/…` tree shape, or a `?`-query an operator is told to type. ⭐ **Nothing depends on this
crate as a library**, so every Rust symbol in it moves freely and never makes a release breaking.

## How we work here — Disciplines & Doctrines · tier **FULL**

This repo runs the entity-OS **Disciplines & Doctrines** methodology at the **Full** tier —
how a complex, non-deterministic runtime (the browser/WASM substrate, far from the spec) is
held where conformance alone can't. The framework is `METHODOLOGY.md` (injected, identical
everywhere); this repo's charter below carries the local grounding, and **it is one of the two
worked instances the framework was reconciled from** — D1–D11 there are the universal set,
D12–D16 here are ours, earned on our own bugs.
- **Disciplines** (invariants — the *what*):
  `docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md` —
  **D1–D16, D18–D21 and D23–D29 ratified** (D17 retired; D22 candidate). ⛔ **These are NUMBERS and
  they get no glosses here** — the D23–D27 one-liners were removed 2026-11-27 (d) for the same
  reason the AP ones went on 11-10: **tier-0 names triggers and does not carry content**, and a
  one-liner was being cited in place of the entry. **Every entry carries its own ratification
  terms, enforcement points and converse; read the entry**, and the converse is half of several
  (D27's: an uncovered read is **not** automatically a defect). The per-diff review questions
  (**nine + 5b**; candidate 10 *NAME THE OPERATION this verb is*; candidate 11 — **WHICH
  COMPOSITION is this, and which coupling direction does it add?**), anti-pattern catalog
  **AP1–AP99**. **Look `D<n>`/`AP<n>` up in the charter's §5 index** (entries:
  `memory/anti-patterns/`). The four that bite at design time: **AP77** derive the population ·
  **AP82** take the FACT · **AP83** COUNTS and SHOWS must agree · **AP94** *end to end* from a GATE
  is about the module.
- **Doctrines** (Feature/Audit procedures — the *how*):
  `docs/architecture/specs/DOCTRINES-BROWSER-SUBSTRATE.md` — open the Feature
  Development Doctrine (F0–F8) for "build X", the Audit Doctrine (A0–A12) for "Y is broken".
- **Substrate models, one per runtime** (ground truth — read before any leak / freeze / lifetime /
  persistence work): `specs/MODEL-BROWSER-WASM-RUNTIME.md` (the browser) · ⭐
  `specs/MODEL-NATIVE-HOST-RUNTIME.md` (**the OS, for B** — no stop signal, no instance guard, a
  runtime it does not own; **rows tagged `[src]`/`[host]`/`[?]`, and a `[?]` is not a fact**).
- **Reactive data-flow model** (ground truth — read before a surface that WRITES and then shows,
  answers or decides): `docs/architecture/specs/MODEL-REACTIVE-DATA-FLOW.md`. Kept before seen ·
  what converges and what cannot · the four facts · the scope as the unit of change.
- **Stakeholder / ownership model** (ground truth — read before any rule about *who owns a piece
  of state*, what may be refreshed from a remote source, or what a cutover, a rollback or a
  deployment may decide on a visitor's behalf):
  `docs/architecture/specs/MODEL-STAKEHOLDERS-AND-OWNERSHIP.md`. Three **positional** roles
  (vendor / deployer / end user — one party often holds all three, which is how they collapse in
  analysis); **two** partitions, only one of which exists; and the deployer↔end-user line is
  **configured per deployment**, so an ownership table is the default when a deployment says
  nothing, never the model. Four design threads each drew this line differently first.
- ⭐⭐ **The composition model** (ground truth — read before designing ANY mechanism, answering *do
  we have X*, or touching the window↔B boundary): `specs/REFERENCE-SUBSTRATE-COMPOSITIONS.md`.
  The layers · the parts · take-vs-leave · the host-duty/UI line · the decision ledger. **Four
  designs in four days went without it.** ⛔⛔ **Which composition we are is TWO answers, by
  deployment** (§5.3, §5.3b): hub-and-spoke with a B, an **unnamed hub-less federation** without —
  and the hub-less one is what every green gate runs. ⭐⭐ **NAME THE RUNG** — §5.3c's ladder (web ·
  native · published trees · `[?]` CDN · `[?]` indexes), and keep its three properties apart:
  **AUTHORITY** (the peer id; a byte source is *trusted for nothing*) · **AVAILABILITY** (live ·
  mirrored · HTTP · CDN) · **REACHABILITY** (the only one a platform limits). **A browser peer
  publishes its own tree; a gap is closed by a bridge peer — that IS the architecture.**
- **The SIGNALING/NETWORK buildout** (this repo as the **browser leg** of `ROADMAP-EXTENSIONS`
  Stage B): `docs/architecture/reviews/BUILDOUT-SIGNALING-AND-NETWORK-EXTENSIONS.md`. Read before
  touching signaling, `§10.3`, transport profiles or liveness — and **add to it** when a
  connectivity change produces a spec finding, so it does not end up as folklore in a handoff.
  Spec sections are cited, not restated; arch wins on all of them.

Session start: read the charter → the model. Task start: open the matching doctrine. Every
feature/audit ends by feeding its lessons back into the disciplines — the ratchet (*a feature
must make us stronger, not weaker*).

## Setup / environment

- **Rust only** — `cargo` + Tauri; **no Node/npm** anywhere in the toolchain.
- WASM toolchain (trunk-style build into `dist/`) for the browser/WebView target.
- Build is `make` over **podman** (see AGENTS-STANDARD). `make e2e-worker` needs a
  Selenium node — **`make e2e-grid` stands up a correct fresh one**; `:4444` is shared
  with other seats, so read `tools/e2e/README.md` and `memory/testing-and-the-gates`.
- **Host needs only `make` + `podman`** — every target MUST run in the image, the desktop GUI
  included. The one thing a container cannot supply is **a display** (Wayland or X11) for
  `make tauri-run`; `make host-run` is the run-native alternative and wants one GUI runtime lib.
  Why each target is containerized as it is, the three load-bearing podman flags and what breaks
  without them, and where a file-transfer share lands: **`memory/containers-and-the-host`**.

## Build & test

```bash
make test          # native suite + two NAMED members: `-p entity-browser-{backend,dispatch}`
make test-tauri    # ⛔⛔ ZERO TESTS since 11-26 (i) — they moved to `backend/`. It only
                   # COMPILES the excluded crate. **Never read its green as coverage.**
make lint          # Clippy (app + backend + dispatch, all named) + UI/i18n/hygiene linters
make lint-tauri    # ⛔ clippy -D warnings for src-tauri, invisible to `make lint`
                   # (excluded) ⇒ **the shell's only gate with teeth**; catches a
                   # dropped `Fatal` (`B-130` `#[must_use]`). In `make check`.
make wasm          # WASM debug → dist/   ← MANDATORY after every change
make build-pair    # which two commits is this build of — is dist/ made of them?
                   # **BRACKET EVERY MEASUREMENT CAMPAIGN** (memory/build-and-release)
make serve         # dist/ on :8480 — every serve target goes through
                   # `tools/cors-serve.py`, never `python3 -m http.server`
make tauri-run     # build WASM + Tauri, launch with stdout logs (active desktop path)
make e2e-grid      # FRESH Selenium node, correctly configured. Run this FIRST
make e2e-worker WEBDRIVER=http://localhost:<yours>  # Worker-mode E2E, headless; refuses unnamed grid
make e2e-phases    # list the e2e test names + phase labels the filters accept
make preview SCENARIO=federated  # a whole deployment, served + checked (B-132)
```

⭐ **`make help` for the rest** — release/`dist`, `site`, the `e2e-webrtc-*` legs, `csp-probe`,
`noscript-check`, `crossimpl-*`, `registry`, `federation`, `pair-serve`, and the knobs each takes.
**The Makefile is the only complete list** (`grep -E '^[a-z][a-z0-9_-]*:' Makefile` ⇒ 125 targets,
against `make help`'s ~40 — hand-maintained, drifts, `AP77`). ⛔ **Not `guides/TOOLS.md`** (`B-115`:
declared *"every make target"*, covered none of nine checked). ⚠ Some e2e targets exit
**2 = INCONCLUSIVE**, not a pass, and `crossimpl-wb-feed-live` needs `XI_CORE_GO_REF` pinned —
`memory/connectivity-webrtc-and-liveness`, `memory/cross-repo-routing-and-claims`.

⛔ **Do not quote a test count from this file, and never quote one without its invocation** — the
denominators drift, and `make e2e-worker` scores differently with `E2E_DISPLAY=1` on this host.
**Re-measure, and say what you measured with.** Why:
`memory/testing-and-the-gates`.

- **Always run `make wasm` after changes.** Native tests run against the Direct arm and
  the native target; they cannot catch WASM/Worker-only breakage (cfg-gated code, missing
  imports, type inference, arm-split panics).
- **`make test` compiles the e2e suite to NOTHING** — `tests/e2e_worker.rs` is
  `#![cfg(feature = "e2e")]`, so a green `make test` is no evidence that file even parses.

### Build-time knobs

⛔⛔ **THIRTEEN, and this file said *"two, and they are the only ones"*.** The eight undocumented
ones decide **what a deployment IS** — the signaling node the web rung needs (`ENTITY_WEBRTC_*`),
whose site a cold boot calls home (`ENTITY_HOME_*`). A baked knob is invisible to a consumer and
unaskable of a running peer ⇒ the list, semantics, precedence (`D25`) and ⛔ **what `make e2e-worker`
forbids**: `DEVELOPER-GUIDE.md` §Build-time knobs. **Gate: `tools/build-knob-lint.py`** — derived;
never recall the count.

## The earned-lesson ledger — `docs/agents/memory/`

**Earned lessons live in `docs/agents/memory/`, opened by trigger and never read end to end.**

**Enter through [`docs/agents/memory/INDEX.md`](docs/agents/memory/INDEX.md)**, which carries the
counts. Every entry was earned by a shipped bug, a measurement, or a falsified gate; the move was
verbatim and the dates are unchanged.

| open this (`docs/agents/memory/<name>.md`) | when you are about to… |
|---|---|
| `substrate-ops-and-the-sdk` | **design a mechanism, or claim the substrate lacks one** |
| `method-how-we-measure` | write a gate, falsify one, run a scripted edit, or make a claim about code |
| `boot-and-availability` | touch the boot path, `sw.js`, the build-update prompt, or a rollback slot |
| `recovery-and-diagnostics` | touch System Recovery (`index.html`'s L1 screen or what it probes), the kill switch, the Problems card, or a failure detector |
| `caching-and-foreign-bytes` | store, refresh or re-encode bytes somebody else authored |
| `deployment-ownership-and-succession` | touch `/entity-deployment.json`, a home site, an origin registry, or a re-key |
| `windows-state-and-hydration` | add or change a window, touch the frame loop, call a fallible web API, persist window state, or read the tree from a new surface or at construction |
| `peers-arms-and-storage` | write across the Direct/Worker split, thread a `peer_id`, **author or read a cross-peer GRANT**, or encode an entity's `data` |
| `connectivity-webrtc-and-liveness` | touch signaling, ICE, transport profiles, pairing, the desktop node, keepalive or liveness. **A connections screen: `REFERENCE-CONNECTIONS-UI` first** |
| `desktop-tauri` | change the desktop shell, its app server, or a service default |
| `containers-and-the-host` | change a `make` target's containerization, a serve path, or a host requirement |
| `publishing-and-the-axes` | change `publish`, an axis, the clean, `--verify`, a signed root, the trust chain, or name resolution |
| `content-sites` | change the site vocabulary, an asset payload, a stored wire shape, either site renderer, link resolution, or the document sandbox |
| `cross-impl-and-vocabulary` | compare bytes with another implementation, or mint a type tag |
| `feed-and-the-social-tier` | touch the feed — reading, composing, mirroring, or the browse list |
| `cross-repo-routing-and-claims` | state the status of another repo, or route a measurement to one |
| `build-and-release` | touch the build pair, the Makefile, cache headers, `sw.js`, a boot-path fetch, `.gitignore`, or a release artifact |
| `testing-and-the-gates` | add a gate, a phase or a budget, run the e2e suite, or explain a red |
| `apps-and-embedded-programs` | change the app host, the iframe tiers, saves, or the programs surface |
| `file-transfer-and-chat` | change offers, the browse cache, or conversation binding |
| `localization-copy-and-the-operator-surface` | change a user-facing string, a refusal message, or a CLI output |

⚠ **A new lesson goes to the area file that matches it, never back to this one.** If none
fits, say so in the handoff — and if a second session says the same, that is the evidence for a
new area file, not for an appendix here. **The ratchet applies to these files:** a lesson lands in the
same session, and when you land something that spends a stated concession, grep for the sentence it retires.
**`GOTCHAS.md` and the AP catalog were folded in here on 2026-11-25** (look an `AP<n>` up in the charter's §5).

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
  surface closes against **S1–S9** (`REFERENCE-UI-DESIGN.md` §2, Doctrine F5.5).
- **What a person expects back lives in the tree (D29):** a field holding
  it is a working copy or an exception with a reason about the DATA, ledgered
  in `REFERENCE-WHERE-STATE-LIVES` with it.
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

## Project structure

Five parts, `base` · `adapters` · `domain` · `shell` · `probes`; a module uses its own part or a lower
one (`tools/part-map.py --check`). **What each holds and where new code goes:
`PROJECT-ARCHITECTURE.md` §Module structure**; the files a session opens first:
`DEVELOPER-GUIDE.md` §Inside `src/`. Below, only the modules with a rule to know first.

- ⭐ `domain/files/person_files.rs` — **the person's files at the convention's address** (`APP-CONVENTION-FILES`:
  `files/{id}/` + `.folder`, `B-106`). The records, the id, F-2/F-3/F-4/F-8. ⛔ **A new place a
  file lives: `specs/MODEL-WHERE-FILES-LIVE.md` first.**
- ⭐ `domain/files/folder_sync.rs` — **keep a shared folder on this peer** (`B-122`): `pull` + a byte pass; *kept* only off the bytes.
- ⭐ **Both bodies, with `file_offer` and `share`, are in `files-host/`** (the loop, page and B) over
  `convention/` (paths); the app keeps the `Peers`-bound half and re-exports (`DESIGN-27-a` slice 5).
- `domain/files/{file_kinds,user_files,kept_files}.rs` — the File Manager's legacy model. **Its
  *private* vs *shared* is a second permission system (AP57)** — three types with one body, three
  content namespaces, sharing by copy — being unwound onto grants (`B-9`, `AUDIT-2026-09-14-d-…`).
  Do not add a type, a namespace or a prefix to decide who may read a file.
- `domain/feed/feed_disclosure.rs` — *is my feed public* (`B-110`): derived from the share set, never a
  second boolean; a one-shot marker stops a default overruling the person. · `adapters/desktop/`
  `device_authorizations.rs` — *is a device waiting to be authorized* (`B-107`, `AP92`): app-wide with
  its own subscription, never a window's render.
- ⛔ `adapters/boot/boot_diagnostics.rs` (the routing mirror) and `adapters/browser/frame_wedge.rs`
  (`FRAME SKIP`) — **two contracts with `index.html`'s L1 console that no compiler checks: grep both
  with it before touching either** (each module's doc, and `memory/recovery-and-diagnostics`).
- ⭐ `backend/` (`entity-browser-backend`) — **B and its host services; NOTHING here may know a window
  exists.** SDK construction, the ws listener, the HTTP app server, rendezvous, the router door, both
  log rings, the manager grant, `config.toml`. Member, **zero `tauri`**; `host::Backend` is what a
  front end holds. `src-tauri/` is the **shell** (window, tray, WebKit switch, bundle, IPC
  forwarders) and ⛔ **the edge is one-way, shell → backend.** A windowless binary over the same
  crate is the point (`DESIGN-2026-11-26-i`: assets · state · fatal exit — ⚠ that third seam is
  **startup refusal**, `B-130`, not shutdown). ⛔⛔ **It is a LIBRARY: no `[[bin]]`, and it calls
  `tokio::spawn` without creating a runtime** — a headless binary must supply process, runtime and
  signal handling, and none exists (`specs/MODEL-NATIVE-HOST-RUNTIME.md` §0).
  `tools/e2e/` + `tests/e2e_worker.rs` — Worker E2E.
- `dispatch/` (`entity-browser-dispatch`) — the arm-agnostic dispatch floor: `DispatchHandle`,
  `fence`, `remote_read`, re-exported by `adapters::entity` at the old paths. ⚠ **CONTINGENT** — its
  stated purpose (hosting our duty on B) was retired by `AUDIT-2026-11-27-b`; it survives only for
  the byte leg, and `BR-25a-2` would delete even that. ⛔ **No spawner there.**
- ⛔ **A move between crate KINDS is a visibility change the diff does not show.** `pub` in a binary
  means nothing; in a member library it is API. `tools/package-export-lint.py` (`make lint`,
  ratcheted) asks *does any consumer name this export*. First run: **18 published by accident.**
- `docs/architecture/{specs,guides,reviews}/`, `docs/plans/`, `docs/archive/`
  (read `docs/archive/INDEX.md` for swept history, not a session diary).

## ⛔ Where the lines are — what is OURS, what is the kernel's

**Read this before `## Boundaries`, and do not read either as *stay away from the SDK*.** That
misreading cost a session (`AUDIT-2026-11-10-e`): *"No SDK-tier code in this repo"* says **write
SDK code in `entity-core-rust`, not here.** It never said *do not use the SDK* — the SDK and the
extension ops are the **first** thing to read when building anything.

| | |
|---|---|
| ⭐ **`bindings/*` — the SDK** (`sdk` · `shell` · `worker-proxy` · `ffi` · `godot`) | **OURS. We are primarily responsible for it** (operator, 2026-11-10: *"we are the ones who manage the SDK"*). It lives in their tree because the crate ships from there and **Godot consumes it too**, not because it is theirs. The arm-split and the subscription wiring are ours outright |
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
  `register_handler` and the `subscription` primitives live there. Likewise `entity-shell` at
  `bindings/shell/`.
- **Don't bake app conventions into the SDK** — path namespaces (`app/entity-browser/...`),
  persistence locations, renderer/runtime types stay here (`app_paths.rs`, `persistence.rs`). No
  app-tier state fields on `PeerManager` or any SDK type.
- **Upstream architecture docs win on overlap** with an internal doc.
  `PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` is the authoritative arm model (prose arch docs on that
  topic are stale).
- **Storage is main-thread IDB-default**; Worker + OPFS is opt-in via `?worker=1`. The old *"Worker
  is the durable default / Direct is ephemeral"* framing is superseded — don't re-derive from it.

## ⛔⛔ Before you design a mechanism: inventory the substrate

⭐⭐ **OPEN `docs/architecture/specs/REFERENCE-SUBSTRATE-COMPOSITIONS.md` FIRST — it is the map, and
its absence is what let four designs in four days carry a false premise** (`AUDIT-2026-11-27-d`).
The layers · the parts and what each must not know · take-vs-leave by layer · **which of arch's seven
named compositions we are** · the host-duty/UI line stated once · the **decision ledger** (locked,
with rationale; deferred, with triggers). **A design that the ladder below already places does not
need writing.**

**We run the entity system; we do not re-implement it.** A kernel, **27 extensions** and an SDK that
wraps them are the parts; a product verb is a **composition** of those plus a thin veneer, or it is a
mistake. The census is **derived, never recalled** — `tools/derive-substrate-ops.py` (in `make
lint`), output at `specs/attachments/substrate-census.md`. ⛔ **Quote the count from there.**

**The four questions, answered in writing before a design exists** — the operator's, 2026-11-10:
**(1)** an **extension operation**? **(2)** an **SDK wrapper**? **(3)** does the **SDK need
enhancing** (`bindings/*` is ours — patch + measure + route)? **(4)** only then is something
genuinely missing — a **proposal**, not a feature. ⭐ The same ladder in seven finer steps, where
**design happens only at step 7**, is arch's `docs/proposals/active/applications/`
`PROPOSAL-GUIDE-APPLICATION-COMPOSITION` §0 — ⚠ **a PROPOSAL, not a landed guide; and read §2 (the
parts) and §7 (S1–S11, the tier's acceptance test) too, not only §0.**

- ⭐ **The procedure and its commands:** `docs/architecture/guides/WORKFLOW-SUBSTRATE-INVENTORY.md`.
  **The ladder's full form, the parts table and the per-module *what it would serve*** are the
  REFERENCE's §3–§4. Below is only what must fire without opening anything.
- ⛔ **TWO QUESTIONS, TWO AUTHORITIES — never one sentence (`A-136`).** *Specified* is the
  extension's own spec manifest (arch's; `SDK-EXTENSION-OPERATIONS` §14 is **derived** from them).
  ⭐ *Dispatchable **on THIS deployment*** is the live peer's `operations()` **alone** — the deployer
  picks what installs, so no document answers it: `composition::supports` over
  `Peers::discover_handler_bindings_async`, both arms since `K-29`. ⛔ **Join on the BINDING PATH,
  never the manifest's `pattern`** (`K-21`a was our own join pinned as their defect). **A surface
  asks for an OPERATION, never an extension**, and never infers one from `Cargo.toml`. ⛔⛔ **A probe
  over what we INSTALLED is silent — not wrong, silent — about what EXISTS**
  (`memory/method-how-we-measure`).
- ⛔⛔ **Do not conclude absence from a DOCUMENT — `D28`.** A **withdrawn arch proposal** is not
  evidence either: a proposal is about what may be MINTED; a composition needs nothing minted.
  ⭐ **`ls ../entity-core-rust/bindings/sdk/src/` first** — **9 of 20 modules had never been named
  here** (≈5,000 lines; `follow` and `reconcile` starred, `inspect` the one nobody had flagged).
  Gate: `tools/substrate-claim-lint.py`.
- ⛔⛔ **A *device* is real, and it is never an authority.** A peer runs on one; a host presents it
  as a surface over peers, agent certificates and grants (`B-138`). What is wrong is a *device*,
  *mine* or *owner* that DECIDES what a peer may do: **authority is a grant.** Object to that usage
  and its layer, never to the word (operator 11-03, 11-25, 11-26;
  `memory/substrate-ops-and-the-sdk`).
- ⛔ **In a report, never write *we have no X* where X is a composition — name the missing call.**
  `revision:pull` ships and two summaries said *"there is no sync"* (`AUDIT-2026-11-10-e`).

- ⛔ **Claiming *do we have X* about OUR OWN tree also takes a command:** `git worktree list` ·
  `git branch -a` · `git merge-base --is-ancestor` (several worktrees exist; a branch claim is not a
  repo claim). Instances: `memory/cross-repo-routing-and-claims`.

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

- **Our one local exception to the standard's outbox rule:** the 132 `ROUTING-*` files under
  `docs/status/` predate the `docs/outbox/` split and **stay there**. New packets go to
  `docs/outbox/`.
- ⛔⛔ **The watermark is not only their outbox — `docs/maps/` is where arch assigns OWNERS.**
  `B-209`: five scrupulous outbox watermarks, **zero reads of `docs/maps/` ever**, and a map had
  already framed a question four of our designs answered from scratch. **Carry a second watermark
  line** — ⛔ **and a watermark is NOT a read: a diff-based one goes green while the map of your own
  area sits unread.** Before designing or routing in an area, **read their map OF IT, in full, once**;
  carry the unread list as a debt with a count (11-28 (i): `A-28h-6` re-filed 17 days late, and the
  red it chased was a declared cut). Both halves: `memory/cross-repo-routing-and-claims`.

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
