# entity-browser-rust — Project Architecture

Rendering is **DOM-only** and peers route through the multi-SDK `Peers`
router. An earlier phase of the project carried an `eframe`/`egui` native
renderer with render modes and a single `PeerManager`; that renderer has been
removed. The active rendering path is HTML DOM.

Authoritative companions: the code, `AGENTS.md`, `IMPLEMENTATION-ARCHITECTURE.md`,
`WINDOW-ARCHITECTURE.md`, and `../../guides/TOOLS.md`.

---

## What this is

Entity Browser is a **binding/app** in the entity-systems stack: a DOM-primary
Rust application built on the Rust reference implementation (`entity-core-rust`)
and its SDK (`entity-sdk`). It is **one worked example of the paradigm, not a
mandate** — it shows how to build an entity-backed application where **the entity
tree IS the data model**: a multi-window manager, content sites, and embedded
HTML/JS apps, all with window state, configuration, and content living in the
tree rather than in Rust fields.

It depends on `entity-core-rust`; nothing depends on it. It ships as a **WASM
browser app** (primary) and a **Tauri desktop shell** (the same WASM frontend in
a native WebView, plus a native backend that can host peers).

## Where it sits in the stack

| Application | Framework | Role |
|---|---|---|
| **Entity Browser** (this repo) | Rust → WASM, HTML DOM | Reference app: browse/manage peers, content sites, embedded apps |
| Entity Workbench | Go TUI | Protocol debugging, developer tooling |
| Entity Studio (Godot) | Godot + gdext | Editor-style workspace |

All consume `entity-core-rust` (or its sibling impls) as the protocol library —
**not** shared UI code. Each renders in its own medium; interop is through the
wire protocol and the entity **type system**, not shared widgets.

**Convergence finding (still true):** independent UI efforts across the workspace
converged on the same primary views — tree navigation, detail/inspector, execute
console, event log, workspace layout. When independent teams in different
languages arrive at the same shape, the primitives are dictating the interface,
not the frameworks. We don't design the window system from scratch; the entity
system shapes it.

## Why DOM (and why the native renderer was dropped)

The project began with a native immediate-mode renderer and DOM as an
accessibility shadow. DOM is the sole render path because:

- **Accessibility = structure.** DOM rendering is accessible because the DOM
  *is* the structure — screen readers, `Ctrl+F`, tab order, form semantics,
  mobile gestures, and responsive CSS all work for free. A native immediate-mode
  canvas needs an accessibility tree bolted on to approximate the same affordances.
- **Reach.** One WASM/DOM codebase hits the browser, the Tauri WebView, and
  (potentially) mobile WebView shells.
- **The dual-renderer phase paid off and ended.** Maintaining parity between two
  renderers created friction; once DOM was clearly primary, the native path was
  removed. There is **no native UI build** — `cargo build` produces a deprecation
  stub, `make native` prints a redirect.

## Rendering: DOM-only

Each window implements `render_dom()` (WASM) to build interactive DOM with event
handlers. This is the **only** render path — there is no canvas path and no
render-mode toggle.

- **Shadow DOM** isolates per-window styles; chrome colors theme via CSS custom
  properties (`src/base/theme_tokens.rs`), content sites via a `--site-*` overlay.
- **Reactivity is subscription-driven** (not snapshot/hash polling, removed in
  Phase 4). Each window owns a `WindowWatch` (`src/adapters/entity/window_watch.rs`) that wraps
  the SDK's L0 `ctx.store().subscribe(prefix, callback)` primitive; tree writes
  flip a per-window dirty flag and the renderer rebuilds only dirty sections.

See `WINDOW-ARCHITECTURE.md` for the window model and `IMPLEMENTATION-ARCHITECTURE.md`
for the action/runtime flow.

## Peers: the multi-SDK `Peers` router

The app-layer peer type is **`Peers`** (`src/adapters/entity/peers.rs`), **not** a single
`PeerManager`. `Peers` holds `sdks: Vec<Sdk>` + `peer_routes: HashMap<peer_id,
idx>`, where `Sdk = Direct(PeerManager) | Worker(WorkerPeerStore)`:

- **Slot 0** is the boot/primary SDK.
- Each `BackendMemory` / `BackendOpfs` peer spawns its **own dedicated Worker
  SDK** (slot ≥ 1).
- Per-peer ops route via `sdk_for(peer_id)`. The Direct/Worker arm is **per-SDK,
  hence per-peer** — a **mixed mode** (Direct primary + Worker backends) is
  normal, not exotic.

⚠️ Lifecycle ops are arm-sensitive (some are twin pairs, some primary-only);
never decide an arm from the primary for a per-peer op. Canonical model +
defects: `../reviews/PEER-SDK-ARM-ARCHITECTURE-REVIEW.md`.

The entity tree is **peer-namespaced**: every path carries the `peer_id` prefix
(e.g. `{peer_id}/system/tree`). The full qualified path is the data model — never
strip the `peer_id`.

## Entity-backed state (the tree IS the model)

Window state lives in the peer's tree, not in Rust struct fields. Window structs
hold only `window_id` + `peer_id`.

```
{peer_id}/app/entity-browser/
  settings/{feature}             — global settings (ui, session, …)
  workspace/windows/{id}/state   — per-window state (navigation, form fields)
```

Path conventions live in `src/base/app_paths.rs` (application layer) — the SDK is
generic (`PeerContext::scope(prefix)`); apps own their `app/{app-id}/…`
namespace. Per-window state is removed from the tree when a window closes; global
state persists across instances. App-tier state that isn't per-window also lives
in the tree, written by small helper modules (`event_log_writer`, `connections`,
`listener_state`, …).

**Access levels** (SDK-OPERATIONS §2.7): **L1 (dispatched)** `ctx.get/.put().await`
— async, capability-checked, routes through `execute("system/tree", …)`; **L0
(direct store)** `ctx.store().get/.put()` — sync, bypasses dispatch, used in
render loops and bootstrapping. Every `store()` call is a visible opt-out from
the security boundary.

## Windows

The roster is **one source** — `standard_window_types` in `src/shell/windowing/window_registry.rs`,
drift-guarded and read by both the registrar and the startup-surface settings control. That function
is the list; this page does not keep a copy. Each `WindowType` carries a `WindowScope` (System | Peer);
the command palette and boot-target picker filter by it.

A window is a model under `src/shell/views/<window>/` (native-testable), a renderer in
`src/shell/dom/<window>.rs` (WASM-only), and its action arms in `src/shell/app/actions.rs`. The
Apps window is one generic `AppWindow` over an app set (the embedded-HTML-apps platform).

## Deployment modes

There is **no** native UI mode: the frontend is the same WASM + DOM code everywhere, and what
differs is what is connected at startup and which storage arm is active.

**Three ways this software is deployed, and they coexist — the first is not a lesser version of the
second:**

1. **The web deployment.** The app is served as a static bundle from an ordinary domain; a visitor
   needs no install. Peers meet over WebRTC, so the **one** piece of infrastructure such a
   deployment requires is a signaling node for connection establishment (plus ICE reflectors, and a
   relay for the network pairs where reflexive candidates are not enough). Durability here is
   per-browser and best-effort — see *Storage honesty* below — so a deployment that spans several
   machines gets its resilience from peers holding each other's data, not from any one store.
2. **The native install.** Adds a real process with a disk: a local store, a listener, the filesystem
   bridge, and the ability to **serve** the rendezvous that deployment 1 needs, so a person can
   supply that infrastructure themselves rather than depend on someone else's.
3. **Published static trees.** The same signed, content-addressed bytes a peer authored, served over
   plain HTTP — sites, feeds, app catalogs, registries. Their value is **availability**: they stay
   readable when the author is offline and they scale to a CDN.

⭐ **Authority, availability and reachability are three separate things, and only the third differs
by platform.**

- **Authority** is the signing identity: a peer id *is* the trust decision, and every byte a reader
  takes is checked against a hash chaining to a signature by it. A host that serves those bytes is
  **trusted for nothing** — it is only where they came from. So a peer **is** the authority for its
  own tree, and a browser peer publishes that tree simply by being reachable.
- **Availability** is a scale, not a flag: live from the author only · a follower or mirror holding
  a copy · a static tree on an HTTP host · a CDN. Each step is more holders of the *same* signed
  bytes. Pushing to a static host raises availability; it confers no authorship.
- **Reachability** is what the platform decides. A browser peer connects over WebRTC but has **no
  inbound listener and no byte server of its own**.

⇒ **and the answer to a reachability gap is another peer, not a different class of participant.**
That is the point of the peer-to-peer design: a rendezvous peer lets an undialable peer be found, a
relay carries a connection that cannot go direct, a follower or mirror holds bytes so they outlive a
session, and one publisher can **gather** another's published feed and serve it onward. Those
bridges are built from ordinary grants, handlers and capabilities — the specified ones, or ones a
particular deployment adds.

### Web browser — WASM peer + DOM (`make wasm` / `make serve`)

Primary focus. The WASM `entity-peer` runs in the browser sandbox (outbound
WebSocket only — no TCP, no listener, no mDNS, no filesystem). **The default is a
durable main-thread IndexedDB *system peer*** (the Direct/IDB arm), keyed on a
stable system seed. A write is committed to disk before it is answered; the
index (types, sizes, path bindings) stays in memory and entity bodies are read
from disk on demand through one bounded cache, so memory tracks what is open,
not what is stored. The store contract is in `IMPLEMENTATION-ARCHITECTURE.md`
§Storage & durability.

- **Worker + OPFS is opt-in via `?worker=1`** (heavy data peers / testing). It
  runs on the same store core, with OPFS sync access handles (Worker-only) as the
  medium, and keeps the same contract.
- **Storage honesty** (`src/adapters/storage/storage_durability/`): arms are `DurableWorker`,
  `DurableDirectIdb` (default), `EphemeralDirect`, `DowngradedToDirect`, and
  `SecondaryTabEphemeral` (a single Web-Lock leader keyed on the system-seed id
  holds the durable store; multi-tab secondaries stay in-memory **on purpose** to
  avoid silent last-writer-wins corruption). Ephemeral arms surface an honest
  "not saved" banner; `navigator.storage.persist()` is requested at boot.

### Tauri desktop — DOM in a native WebView (`make tauri-run`)

The **same WASM frontend** runs in a WebKitGTK WebView, routed through the same
main-thread IDB system-peer default (WebKitGTK is forced-Direct — no worker-OPFS).

⭐ **The desktop *is* its native peer.** That peer lives in its own crate,
`entity-browser-backend`, which does not depend on Tauri at all: it owns the store, the listener,
the local HTTP app server and the rendezvous. The Tauri crate is a **shell** over it — window, tray,
WebView and bundling — and the dependency runs one way only, shell → backend. The WebView is a
front end, not the desktop. ⚠ The point of that split is to make a windowless build possible;
**that binary does not exist yet** — the backend crate is a library, and today Tauri supplies its
process, its async runtime and its lifetime.

Native peers are durably tree-persisted using the GUIDE-PERSISTENCE spec layout
`~/.entity/peers/{name}/{keypair,config.toml,store.db}` (SQLite tree).

WebKitGTK IndexedDB durability for the WebView frontend has been measured
(files kept across relaunch), as has backend-peer SQLite persistence.
WebKitGTK has no `navigator.storage`, so the desktop cannot request persistent
storage or read its quota.

**The protocol is the interface** —
building the UI against protocol access (not privileged internal access) means it
works with any peer, local or remote, in any implementation.

## Action flow (brief)

DOM events produce `Action` values → `process_actions()` dispatches: **sync**
actions (window ops) immediately; **async** actions (connect, execute, listen) via
`spawn_local`. `handle_action(&mut self, action, &Peers)` decodes a window's event: it
writes the window's own view state (`WindowState`) and runs a verb through `act`; the verb
itself lives outside the window (§Module structure, *Where new code goes*). Execute always routes through the local primary
peer; the handler URI decides local (`system/tree`) vs remote
(`entity://{pid}/system/tree`). Full detail: `IMPLEMENTATION-ARCHITECTURE.md`.

## Dependencies

Primary dep is **`entity-sdk`** (wraps `entity-peer` + leaf crates with
`EntitySDK` / `PeerContext` / scope handles / subscription primitives). Feature
`native-ws` forwards to `entity-peer/websocket` + `entity-sdk/native-ws` (native
WS listener); WASM uses `BrowserWebSocketConnector` (no feature flag). Direct leaf
deps still imported by view/app code: `entity-ecf`, `entity-peer`, `entity-crypto`,
`entity-handler`, `entity-capability`, `entity-entity`, `entity-hash`,
`entity-store`, `entity-types`, plus the `bindings/{shell, wasm-worker-proxy,
wasm-worker-protocol, wasm-worker-host}` crates. No `eframe`/`egui`/`accesskit`.

## Module structure

The crate is five **parts**, lowest first. A module may use its own part or a lower one, and no part
uses `probes`. Rust cannot express a direction between modules, so `tools/part-map.py --check` holds
it in `make lint` (`--sinkable` lists modules filed higher than anything they use).

| part | what it is | its groups |
|---|---|---|
| `base` | vocabulary below everything: ids, app paths, i18n, formatting, theme tokens, the site wire format. Uses nothing of ours | — |
| `adapters` | our code over the substrates, below the conventions and with no DOM | `entity/` (`Peers` and its two arms, the writers, subscriptions) · `browser/` · `desktop/` (Tauri) · `connectivity/` · `storage/` · `boot/` · `runtime/` (the app's own in-memory outcome state) |
| `domain` | the conventions as this host keeps them: sharing, files, the feed, apps, content sites | `feed/` · `files/` · `apps/` · `content_site/` |
| `shell` | windows, the DOM and the app | `app/` (`EntityApp`, split by owner; `start.rs` is the boot) · `windowing/` · `views/` (window models) · `dom/` (renderers) · `cli/` (the native CLI) · `app_host/` · `monitor/` |
| `probes` | diagnostics and cross-implementation fixtures, behind `test` or the `probes` feature | — |

`src/lib.rs` is the crate root: the module list and the two entry points, the native `cli_main` (the
CLI, `shell::cli`) and the WASM `start` (`shell::app::start`). The parts are private, and the library
exports items by name, never a part: a `pub mod` there would stop rustc reporting any unused `pub` under
it. `src/main.rs` is the `entity-browser` binary, a user of the library, so a file under `tests/` can be
one too.

`worker/` is the Worker-arm binary (`entity-worker`), a package of its own in the same workspace because it
shares no code with the app: a binary inside the app's package would compile the app's library too. It
declares the Worker peer's extension set in its manifest, and links with the app's memory limits
(`build-support/wasm_memory.rs`). `src-tauri/` is the desktop shell, a separate Cargo project.
`node/` is the native peer with no window (`entity-browser-node`): a binary over `backend/` that supplies the
process, the runtime and the signals, and embeds `dist/` at build time. It links no graphics library.

Code names an item through its part — `crate::adapters::entity::peers::Peers` — so a `use` line says
which way its edge goes. Two names are also re-exported at the crate root because they are vocabulary:
`crate::i18n` and `crate::app_paths`.

**Where new code goes:**
- a window: its model in `shell/views/<window>/`, its renderer in `shell/dom/<window>.rs`, and its type
  in `standard_window_types`. **The window shows and asks; it does not do the work;**
- ⭐ **a verb** — anything a person does that changes their data or reaches a peer (rename, delete,
  share, keep, sync, upload): `async fn(&DispatchHandle, …) -> Result<…>` (or over `&dyn HostPeer`) in the
  package that owns the data: an application-SDK crate in core-rust's `bindings/sdk-conventions/` (`entity-sdk-files`, `-exchange`, `-feed`, `-chat`, `-published`; ours, `B-345`), else `domain`, with every guard it needs inside it and no
  i18n, DOM, spawn or `cfg(target_arch)`. B, the CLI and a native test then run the same body. The
  window calls it through `shell::windowing::act::act` and turns the outcome into what it says
  (Files › Rename's folder branch is the worked example). `tools/window-logic-lint.py` counts the
  calls by which a window does the work itself, and that count only goes down;
- ⭐⭐ **something a peer keeps doing with no window open** (keeping a subject current, a sync, a
  reconcile): a **duty**, never a window's timer. A new kind of kept subject is **`impl KeptKind`** in the
  package that owns its records (`entity_sdk::keep::KeptKind`, re-exported by `entity_sdk_exchange`: which records
  declare it, and one pass over `&dyn HostPeer`), plus one line in `entity_sdk_duties::standard_kinds`; **neither host names a
  kind** (a page-only kind is a named extra, `domain::kept`). A package asks its host for anything only
  through **`entity_sdk_port::HostPeer`** (`DESIGN-2026-12-08-j`); the page and B each implement it once;
- a record, codec or rule of a convention: `domain`, in its group;
- ⭐ **anything that could run on both the page and B** (a verb, a kind, a record's address): the application SDK,
  `bindings/sdk-conventions/` (`DESIGN-2026-12-09-f`). Here stay the platform's own (the page's `Peers`, B's process) and the
  windows. *"Most of the stuff that could run in both envs"*, the operator, 12-09 (f);
- a seam over the SDK, the browser or Tauri, with no DOM: `adapters`, in the group of the substrate it
  names (an SDK wrapper itself belongs in the SDK, `entity-core-rust`'s `bindings/`);
- a name or helper more than one part needs, which uses nothing of ours: `base`;
- a test or measurement instrument: `probes`, behind its feature.

Then run `python3 tools/part-map.py --check`.

## Forward direction (still-valid concepts)

- **Type renderer registry** — map entity types to render functions with a
  degradation hierarchy (type-specific → type-definition-structural → extends-chain
  → CBOR diagnostic). Transforms a tree inspector into a content viewer.
- **Projection model** — each window is a projection of the tree (selection +
  ordering + manifestation); windows coordinate through shared tree state, not
  direct coupling.
- **Command registry** — evolve the `Action` enum into a discoverable command set
  (command palette already consumes it).

## Documentation index

| Doc | Contents |
|---|---|
| `SYSTEM-VISION.md` | Orientation — what this is for and where it's going. Start here. |
| `PROJECT-ARCHITECTURE.md` | This doc — overview, peers router, deployment modes, modules. |
| `IMPLEMENTATION-ARCHITECTURE.md` | How it's built — runtime, action flow, peer/SDK arm, dependencies. |
| `WINDOW-ARCHITECTURE.md` | Window model, multi-instance, entity-backed state. |
| `ENTITY-APP-FRAMEWORK.md` | App-layer conventions — `app/{app-id}/…`, model→output→render. |
| `ENTITY-SDK-API.md` | The SDK surface this app consumes (the app-side view). |
| `../../guides/TOOLS.md` | Complete command/tool reference (make targets, publish CLI, knobs). |
| `../../guides/DEVELOPER-GUIDE.md` | Working in the codebase — adding/modifying a window. |
| `../../guides/DESIGN-PRINCIPLES.md` | The governing principles. |
| `../../guides/SHELL.md` | The in-app entity shell verb reference. |
