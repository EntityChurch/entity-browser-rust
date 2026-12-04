# Developer Guide

How to work in this codebase. **Canonical sources of truth are the
code and the dated review docs** (esp.
`docs/architecture/reviews/PEER-SDK-ARM-ARCHITECTURE-REVIEW.md`
and `AGENTS.md`). The older prose specs
(`PROJECT-ARCHITECTURE.md`, `WINDOW-ARCHITECTURE.md`,
`IMPLEMENTATION-ARCHITECTURE.md`) are partly stale — prefer this
guide + the code.

## Quick Reference

```bash
make test          # native unit + integration suites (peer/sdk/shell/inspectability)
make lint          # clippy
make wasm          # WASM debug → dist/  (ALWAYS run after changes)
make wasm-release  # WASM release → dist/
make serve         # serve dist/ on :8081 (plain browser)
make tauri-run     # build WASM + Tauri, launch (active desktop)
make e2e-worker    # full worker E2E (Selenium); mandatory for peer/routing changes
make native        # DEPRECATED — prints a redirect (there is no native UI)
```

The core `make build`/`wasm`/`test`/`lint` targets also run **bare-box in a
podman toolchain container** (only `make` + `podman` on the host) — see the
README "Build & run" section and the full
[`TOOLS.md`](TOOLS.md) command reference.

**Always run `make wasm` after changes** — native tests cannot catch
WASM compile errors (cfg-gated code, missing imports, type inference).
There is **no native UI**: the only render path is DOM (WASM).

## Architecture in one screen

- **`Peers` (`src/adapters/entity/peers.rs`)** is the app-layer peer entry point — a
  multi-SDK router, **not** a single `PeerManager`. It holds
  `sdks: Vec<Sdk>` (`Sdk = Direct(PeerManager) | Worker(WorkerPeerStore)`)
  + a `peer_id → slot` route map. Per-peer ops route via the target
  peer's owning SDK. Mixed mode (Direct primary + Worker backends) is
  normal. The SDK tier itself (`EntitySDK`, `PeerContext`,
  `PeerManager`, subscriptions) lives in the external `entity-sdk`
  crate, not this repo.
- **`PeerHost` (same file) is `Peers`' owner face**: the verbs that create,
  delete, attach, rename or rewire a peer, and the Direct SDK itself. `EntityApp`
  holds the one `PeerHost` and lends `&Peers` to everything else (it derefs), so a
  window, view or domain function cannot call an owner verb: the compiler refuses
  it. A window that needs one emits an `Action` (`DeletePeer`, `RenamePeer`,
  `CreatePeer`) and `shell/app/` performs it. `escape_hatch_budget` names every
  file that names `PeerHost`. To ask *"is the primary Direct?"*, a surface calls
  `Peers::primary_is_direct()`.
- **`WindowManager` (`src/shell/windowing/window.rs`)** holds `Vec<WindowInstance>`;
  each has an id and a `Box<dyn WindowView>`.
- **`EntityApp` (`src/shell/app/mod.rs`)** is wasm-only. `frame()` runs on rAF:
  drains DOM events → `Action` values → `process_actions()` (sync
  window ops handled inline; async peer ops `spawn_local`'d) →
  `handle_action(&Action, &Peers)` for window-targeted events.
- **Entity-backed state**: windows hold only `window_id` + `peer_id`.
  All state lives in the peer's tree under
  `{peer_id}/app/entity-browser/...` (see `src/base/app_paths.rs`;
  always pass the `app_paths::APP_ID` constant).
- **Reactivity is subscription-driven, not snapshot/hash.** Each
  window owns a `WindowWatch` (`src/adapters/entity/window_watch.rs`). On creation it
  subscribes to the tree paths its render reads; a tree write flips
  the window's dirty flag; the DOM renderer rebuilds only dirty
  sections. (The old generation/snapshot mechanism was removed in
  Phase 4 — do not reintroduce polling/hashing.)
- **Model / output / render**: views are split into `model.rs`
  (state + `from_entity`/`to_entity` + `render_output`),
  `output.rs` (renderer-neutral output struct), and the DOM builder
  in `src/shell/dom/<view>.rs`.

## Stage / phase numbering glossary

Three **unrelated** schemes overload "Stage"/"Phase" (they appear
together in `peers.rs`). Disambiguate by scheme → owning doc:

| Scheme | Means | Authority |
|---|---|---|
| **Stage A–G** | Entity-tree perf/refactor (local-mirror, per-event sub, caches, lazy QR) | `../specs/ENTITY-TREE-REFACTOR-DESIGN.md`, `../reviews/PERF-ANALYSIS.md` §0.* |
| **Stage 2A–2C** | Multi-SDK rollout (single-SDK invariant → `attach_worker_sdk` → persisted backends) | `../reviews/PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` §5 |
| **§4.1–§4.5** | Peer/SDK-arm API refactor sub-items (twin-collapse, `*_primary`, type-routing) | `../reviews/PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` §4, §8.* |
| **Phase 0–3.3** | WASM worker migration | `../WORKER-MODE-LIVING-DOC.md` §5 |
| **Phase N** in `tests/e2e_worker.rs` | E2E test step ordinals — unrelated to the above | the test file itself |

## How to Add a New Window Type

⭐ **Start with `make new-window NAME=snake_name [TITLE="Title Case"]`.** It writes the view, its
model and its renderer, and registers all of it: the module lists, `standard_window_types`, a menu
group, the roster count, the title in the i18n catalog, and the hydration census row. The state it
writes is a `StateRecord` behind `WindowState` (`src/shell/windowing/window_state.rs`). Render reads
are type-checked, and every change is `WindowState::update`, a read-modify-write over
`Peers::rewrite`. So the safe shape is the one you start from. Then translate the title (the i18n
gates in `make lint` name the 30 overlays), run `make test`, `make lint` and `make wasm`, and close
the window against S1–S8. `make new-window-check` proves the scaffold itself still passes all three.

The rest of this section is what the scaffold writes, and what a window that keeps a session cache
(the Query Console shape, below) does instead.

Views live in `src/shell/views/<name>/` as a module (`mod.rs`, `model.rs`,
`output.rs`). Model the new one on an existing view —
`src/shell/views/query_console/` is a good canonical reference.

### 1. The view struct + factory (`src/shell/views/my_window/mod.rs`)

```rust
use crate::action::Action;
use crate::peers::{Peers, WriteBase};
use crate::window::{WindowId, WindowType, WindowView, WindowScope};
use crate::window_watch::WindowWatch;

pub struct MyWindow {
    window_id: WindowId,
    peer_id: String,
    // model: MyWindowModel,   // state + from_entity/to_entity + render_output
    watch: WindowWatch,
}

impl MyWindow {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        Self { window_id, peer_id, watch: WindowWatch::new() }
    }

    pub fn window_type() -> WindowType {
        WindowType {
            name: "My Window",
            description: "Does something useful",
            // System = always binds the system peer; Peer = binds the
            // palette-selected peer.
            scope: WindowScope::Peer,
            // Factory signature is `fn(WindowId, &str, &Peers)`.
            create: |id, peer_id, pm| {
                let mut window = MyWindow::new(id, peer_id.to_string());
                // window.model.initialize(pm);   // ensure state in tree
                // Subscribe the watch to every tree path render reads
                // so writes flip the dirty flag:
                pm.watch_prefix(
                    &mut window.watch,
                    &window.peer_id,
                    crate::app_paths::window_state_path(
                        crate::app_paths::APP_ID, &window.peer_id, window.window_id),
                );
                Box::new(window)
            },
        }
    }
}

impl WindowView for MyWindow {
    fn title(&self) -> String { "My Window".into() }
    fn type_name(&self) -> &'static str { "My Window" }
    fn peer_id(&self) -> &str { &self.peer_id }
    fn watch(&self) -> &WindowWatch { &self.watch }

    fn handle_action(&mut self, action: &Action, peers: &Peers) {
        if let Action::WindowEvent { window_id, event, value }
            = action {
            if *window_id != self.window_id { return; }
            let path = crate::app_paths::window_state_path(
                crate::app_paths::APP_ID, &self.peer_id, self.window_id);
            // Ask what the write may build on — never
            // `get_entity(..).unwrap_or_default()` (see "Reads" below).
            let base = match peers.read_for_write(&self.peer_id, &path) {
                WriteBase::Here(e) => MyState::from_entity(&e),
                WriteBase::Absent => MyState::default(),
                // Stored, not read yet: write nothing. The read has
                // started; the next event finds it.
                WriteBase::NotYet => return,
            };
            let next = base.apply(event, value);
            // The write fires the subscription, which flips this
            // window's dirty flag.
            peers.dispatch_write(&self.peer_id, &path, next.to_entity());
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn render_dom(
        &self,
        container: &web_sys::Element,
        peers: &Peers,
        ctx: &crate::dom::util::DomCtx,
    ) {
        use crate::dom::{util, theme};
        util::clear_children(container);
        let wrapper = util::create_element("div");
        wrapper.set_attribute("style", theme::SECTION).ok();
        // build DOM from model output; use ctx.* for event handlers
        util::append(container, &wrapper);
    }
}
```

### 2. Register the module

`src/shell/views/mod.rs`: `pub mod my_window;` (and re-export the window
type if the module pattern there does so).

### 3. Register the window type

Add it to `standard_window_types` in `src/shell/windowing/window_registry.rs`:

```rust
MyWindow::window_type(),
```

That list is the one source: `build_wasm_app` (`src/shell/app/mod.rs`) registers exactly
its entries, and the settings UI reads their metadata from the same list.

### What you implement vs. get for free

- **You implement**: the model (state + CBOR `from_entity`/
  `to_entity` + `render_output`), `render_dom`, `handle_action`, the
  `WindowWatch` subscriptions, and tests (state round-trip +
  `handle_action`).
- **Free**: command-palette listing + spawn/close, the window chrome
  (header/badge/close), dirty-section skip (no rebuild when nothing
  changed), entity-backed state with tree cleanup on close, theme
  constants, responsive layout.

### State paths

Per-window: `app_paths::window_state_path(APP_ID, peer_id, window_id)`
— unique per instance, removed on close. Global/shared:
`app_paths::settings_path(APP_ID, peer_id, "feature")` — seed it with
`peers.seed_state_if_absent`, never a `get_entity` miss followed by a
write, so a second window (or a reload whose read has not landed yet)
doesn't clobber the first. A window that restores persisted state
implements `hydrate_durable`: `WindowManager::spawn` calls it with the
authoritative async read. Entity types use the `app/state/` prefix
(e.g. `app/state/setting`).

### DOM event handlers — use `DomCtx`, never `Closure::forget()`

```rust
ctx.on_window_event(&btn, "click", "event_name", "value"); // static WindowEvent
ctx.on_select_change(&select, "event_name");               // <select> change
ctx.on_action(&btn, "click", Action::ClearEventLog);       // any Action
ctx.listen(&btn, "click", move |_| { /* custom */ });      // complex
```

Closures are stored in `DomCtx` and freed on each rebuild. Style via
`crate::dom::theme` constants.

### Styling & theming the window

The boundary rule is `REFERENCE-THEMING.md` §11 — read it before adding
any style. The short form for a new window:

- **Build controls from the atoms** (`dom/components.rs`: `button`,
  `text_input`, `select`, `checkbox`, `radio`, `field`, `card`, `table`,
  chips, states) — never `create_element("button"|"input"|…)` in a view;
  `tools/ui-lint.sh` (in `make lint`) fails the diff.
- **Every color is `var(--token, #literal)`** — tokens live in
  `src/base/theme_tokens.rs`; semantic status colors via
  `theme_tokens::STATUS_OK/ERR/INFO/WARN`; spacing from `theme::SP_*`.
  Raw hex in a view is a lint failure.
- **Shared widget looks** come from `dom/theme.rs` consts; window-specific
  styles stay inline in the view, fully tokenized.
- Close the window against **S1–S8** (`REFERENCE-UI-DESIGN.md` §2) before
  calling it done (Doctrine F5.5).

## Access levels (SDK-OPERATIONS §2.7)

- **L1 (dispatched)**: `ctx.get/.put(...).await` — async,
  capability-checked, routes through `execute("system/tree", …)`.
- **L0 (direct store)**: `ctx.store().get/.put(...)` — sync, bypasses
  dispatch. Every `store()` call is a visible opt-out from the security
  boundary; window code does not call it (use the router methods below).

### Reads: a synchronous `None` is not "nothing there"

Entity bodies live on disk, not in memory. After a reload, the first
synchronous read of a stored entity starts loading it and answers
*not yet*; the window re-renders when the body arrives. So a
synchronous read has four answers, and `get_entity`'s `None` stands for
three of them:

| answer | means | `entity_read` | `read_for_write` |
|---|---|---|---|
| here | read, in hand | `HeldRead::Ready(e)` | `WriteBase::Here(e)` |
| loading | stored, being read | `HeldRead::Loading` | `WriteBase::NotYet` |
| unreadable | stored, failed to read | `HeldRead::Unreadable` | `WriteBase::NotYet` |
| not held | nothing at that path | `HeldRead::NotHeld` | `WriteBase::Absent` |

- **Rendering** may use `get_entity` and show an empty or loading state
  on `None`: the subscription repaints when the body lands.
- **Writing anything derived from a read** asks `read_for_write` first
  and writes nothing on `NotYet`. Taking a not-yet-loaded `None` for
  "absent" and writing a default over it is how one click can reset a
  whole settings record. `make lint` runs `tools/write-over-read-lint.py`,
  which flags a new `get_entity` → default → write chain.
- **Asking whether something exists, or how big it is,** uses
  `has_entity`, `entity_header` or `entity_hash`. None of these reads
  the body.

App code reaches these via `Peers` router methods (`get_entity`,
`dispatch_write`, `query`, `count`, `execute`, `watch_prefix`,
`observe_with_events`, …), which pick the target peer's arm
automatically — never branch the transport arm in a window.

`peers.peer_context(&self.peer_id)` resolves to a borrowable `PeerContext`
**only on the Direct arm** (it is `Some` for Direct-hosted peers, `None` on the
Worker arm) — so it is for render-time L0 reads on Direct, not a general per-peer
entry point. For anything per-peer, go through the router methods above (both
arms). There is **no `peer_context_or_default` helper**: its
silent fall-back-to-primary would be the default-to-primary anti-pattern (AP2) and
it panicked on the Worker arm — see
`../reviews/PEER-SDK-ARM-ARCHITECTURE-REVIEW.md` §3.3/§4.4.

## File Organization

### The code surfaces

This is **one application crate (a library and its binary) and the Worker binary beside it**, plus two
code surfaces that are not part of either. Knowing which you are in matters before you change anything:

| | |
|---|---|
| `src/` | the application: the library (`src/lib.rs`, every module) and its binary |
| `src/main.rs` → `entity-browser` | on `wasm32`, the browser/WebView frontend (`shell::app::start`). On native it is **not** the UI: it is the command line (`shell::cli`: `publish`, `registry`, `builds`), and `EntityApp` is never instantiated |
| `worker/` → `entity-worker` | the Worker-arm binary, produced on `wasm32` builds and spawned by the main thread. **Its own package**, sharing no code with the app; its manifest is where the Worker peer's extensions are declared, so a feature added to the app's `entity-sdk` list belongs there too |
| `src-tauri/` | the desktop backend (Rust over IPC). A **separate, workspace-excluded package** with its own test suite — a total from `make test` says nothing about it |
| `index.html` | not just a shell. It carries the pre-WASM boot path and the recovery console in plain inline JavaScript, which no compiler checks |

### Inside `src/`

Five **parts**, lowest first — `base`, `adapters`, `domain`, `shell`, `probes` — each a directory,
and a module may use only its own part or a lower one (`tools/part-map.py --check`, in `make lint`).
The table of what each part holds, its groups, and **where new code goes** is
`PROJECT-ARCHITECTURE.md` §Module structure; it is kept there and nowhere else.

The landmarks you will open first:

```
src/
  lib.rs                          the crate root: the module list and the two entry points
  main.rs                         the entity-browser binary, a user of the library
  adapters/entity/peers.rs        Peers: multi-SDK router (Direct|Worker), per-peer routing;
                                  PeerHost: its owner face, held by EntityApp only
  adapters/entity/window_watch.rs WindowWatch (subscription-driven dirty flag)
  base/app_paths.rs               app/{APP_ID}/... path helpers — the app's namespace
  shell/action.rs                 the Action enum — every user intent
  shell/app/                      EntityApp (wasm-only), one file per owner; start.rs is the boot
  shell/windowing/                WindowView, WindowType, WindowManager, the roster, the desk
  shell/views/<name>/             ONE DIRECTORY PER WINDOW: mod.rs + model.rs + output.rs
  shell/dom/                      the DOM renderer: one builder per window, components.rs (the
                                  UI atoms), theme.rs + style.rs (tokens), util.rs (DomCtx)
  shell/cli/                      the native command line
```

### The one contract to know before adding a window

**`views/<name>/` and `dom/<name>.rs` are two halves of one window, and the
split is deliberate.** `model.rs` holds the logic and decides everything;
`output.rs` declares a renderer-neutral struct of **catalog keys, never
sentences**; `dom/<name>.rs` is a pure consumer of that struct and decides
nothing — not even which of several messages applies, because that choice is
usually the rule itself and a renderer has no business making it.

Every window directory has exactly one matching DOM builder. If you add one,
add both. §"How to Add a New Window Type" above walks it through.

### Conventions inside a part

A family of modules is a **directory** inside its part — `domain/feed/`, `domain/files/`,
`shell/windowing/`, `adapters/connectivity/` — never a filename prefix at a part's top level. A
module keeps its name when it moves into one, so `feed_body` is `crate::domain::feed::feed_body`.
Code names an item through its part; only `crate::i18n` and `crate::app_paths` are also re-exported
at the crate root. Each module carries its own doc comment saying what it owns and what it
deliberately does not.

### What is NOT here

The SDK tier — `EntitySDK`, `PeerContext`, `PeerManager`, `register_handler`
and the subscription primitives — is **not in this repo.** It is the
`entity-sdk` crate at `../entity-core-rust/bindings/sdk/`, shared with other
consumers of the same substrate. Don't add SDK-tier code here, and don't bake
this application's conventions (its path namespaces, its persistence
locations, its renderer types) into the SDK; those stay in `base/app_paths.rs` and
`adapters/storage/persistence.rs`.

## Build-time knobs

**Moved here from `AGENTS.md` on 2026-11-27** — tier-0 names a trigger and does not carry the content
(`agents-size-lint`'s own message), and this is content.

- **Knowledge Base is opt-in** — default builds embed 0 docs. `KB_DOCS_ROOT=..` (the workspace parent)
  or `=docs`; optional `KB_DOCS_MAX_AGE_DAYS` / `KB_DOCS_MAX_BYTES`. The build prints the count.
- **`ENTITY_STARTUP_SURFACE`** (`build.rs` → `session_config::boot_default`) bakes the cold-boot
  **surface axis** only: `chrome` (default) / `site` / `window` (+ `ENTITY_STARTUP_WINDOW_TYPE`). A
  typo fails the build; it seeds only the absent-config case, so a persisted config wins on a warm
  boot. The granular posture (`site_mode`, `peer_creation_enabled`, locked kiosk) is a per-domain
  `/entity-deployment.json` concern, **not** a build knob.
- ⛔ **Never set either for `make e2e-worker`** — it expects `chrome` and zero embedded docs.

### The full list — **13 knobs**, derived rather than kept

A build-time knob decides what a deployment *is*: which signaling node a browser rendezvouses
through, whose site a cold boot calls home, which surface opens. It is **baked into the binary**, so
a consumer cannot see it and a running peer cannot be asked — **this section is the only road.**
`tools/build-knob-lint.py` (in `make lint`) derives the list from `build.rs`'s
`rerun-if-env-changed` lines plus every `option_env!` under `src/`, and fails when one is missing
here, so the list cannot quietly fall behind the build again.

**The signaling node this build rendezvouses through** (`src/base/webrtc.rs`,
`webrtc_provisioning_default`):

- **`ENTITY_WEBRTC_NODE_PEER`** + **`ENTITY_WEBRTC_NODE_ADDR`** — the §6.5 node. ⛔ **Both or
  neither**: the build *refuses* a half-config, because *"one alone provisions nothing while looking
  configured"*. `ADDR` must be `ws://` or `wss://` (*"a node is dialed, not fetched"*) — a wrong
  scheme fails the build rather than becoming an unreachable rendezvous. A default build bakes none
  and **provisions no establisher on any worker**.
  - ⭐ **Why it exists: the pairing problem.** Bake the serving machine's own node and *"the URL they
    already have to type can BE the pairing"* — a browser that merely loads the app is provisioned,
    with no QR and no camera (which an insecure origin does not have anyway).
  - ⚠ **It is the LOWEST precedence of three** (`adapters/connectivity/connectors.rs`): a user's
    durable connector selection beats `?webrtc_node_*` in the URL, which beats this. **`D25`** — the
    URL used to win, and a person who configured a node *"met at their new node and stayed reachable
    only at the URL's."*
  - ⚠ **This is the testing/dev layer by its own doc.** The production per-domain mechanism is
    `/entity-deployment.json`, and carrying the node there **is not wired** (`InitParams.webrtc` is
    Init-only upstream, so it needs a pre-spawn fetch).
- **`ENTITY_WEBRTC_ICE`** — the ICE servers (reflectors) that build's provisioning carries.
  ⛔ A **relay** is a separate concern with credentials (`Connector.relay*`), never a scheme typed
  into this list.

**Whose site a cold boot calls home** (`src/shell/session_config.rs`; all four empty by default):

- **`ENTITY_HOME_PEER`** · **`ENTITY_HOME_SITE`** · **`ENTITY_HOME_LOC`** (landing path within the
  site, `""` = root) · **`ENTITY_HOME_ORIGIN`** (the http(s) origin that peer's published artifacts
  are fetched from; it **seeds the site-origin registry**). A bad `ORIGIN` scheme **panics** the
  build; `PEER` xor `ORIGIN` set is a **build warning**, since a remote home needs both to resolve.

**Localization:**

- **`I18N_LOCALES_ROOT`** — where the locale JSONs are read from (default `locales/`; an explicit
  empty value means lean, `en`-only). These layer *over* the in-code English.

## Testing

`make test` runs the native unit tests and the integration suites
(peer-integration, sdk-consumer, shell-verb, inspectability). Worker-mode
behaviour (peer routing, worker-boot async route registration,
shadow-DOM, KB persistence, backend-peer create/classify/delete) is
only exercised by `make e2e-worker` — **mandatory** for any change to
peer routing / arm dispatch (compile + unit tests structurally cannot
catch those). See `tests/e2e_worker.rs`.

`make e2e-worker` needs a Selenium Firefox node: `make e2e-grid` stands up
a correctly configured one (`:4444` by default, which other checkouts may
share; `GRID_PORT=<port>` with `WEBDRIVER=http://localhost:<port>` picks
another). It serves its own dist on **:8092** (`E2E_HTTP_PORT`), not :8081, so it runs alongside `make serve`. Build the **default** wasm
for it — never `KB_DOCS_ROOT=...` (a large embedded corpus floods the
worker OPFS and destabilises the KB-persistence phases). Full setup,
troubleshooting (stuck-session restart), and the **raw-WebDriver
screenshot recipe for visual/mobile verification** are in
`tools/e2e/README.md` — that recipe is the way to actually confirm
responsive/phone layout, not just code-soundness.

**Knowledge Base ingest is opt-in** (default = 0 embedded docs). It
only ever seeds the system/primary peer, never backend peers. Build
knobs: `KB_DOCS_ROOT` (unset = none; `..` = workspace parent; `docs` =
this crate), `KB_DOCS_MAX_AGE_DAYS`, `KB_DOCS_MAX_BYTES`. See
`build.rs` and `TOOLS.md`.

## Known Limitations

- DOM rebuilds a whole window *section* when its dirty flag is set
  (per-section, not per-element diffing).
- Per-window results currently surface via the shared event log.
- QR photo scanning sensitivity varies; Safari has no
  `BarcodeDetector` (photo + manual entry only).
