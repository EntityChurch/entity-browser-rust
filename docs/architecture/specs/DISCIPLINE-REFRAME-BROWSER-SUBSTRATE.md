# Discipline Reframe — Browser/WASM Substrate

> **Status:** Discipline charter for **Dom** (this repo, `entity-browser-rust`).
> Supersedes the working framing of this project as "the DOM frontend POC
> for the entity system." Going forward this project is **an L5 application
> running on two stacked userspace operating systems — the browser (the
> W3C sandbox) for display/input/storage/processes, and the entity-system
> kernel (L0–L2.5) for state/dispatch/capability — and our discipline is to
> act like that.**
>
> **Why now.** Dom started as a proof-of-concept. It is now the **flagship
> deployment** of the entity system: the web/Tauri path is the one users
> actually hit, and Godot is months behind on native and has no web path.
> The POC framing has to end. This charter is the end of it.
>
> **Provenance.** This is the browser-substrate translation of Godot's
> discipline arc (the "EOS reframe"): the Godot reframe, runtime model,
> core reference, roadmap DAG, drift audit, foundation retrospective, and
> workbench-dev guide (all in `../godot-entity-core-rust/docs/`).
> **We do not copy their substrate.** Their middle OS layer is Godot 4; ours
> is the browser. The *method* — name the sandwich, mine the OS/web-platform
> canon for convergent rules, map each rule onto a named seam, turn each into
> a review question — is identical. Only the substrate row changes. Where
> their rule is about the shared entity-OS layer it transfers verbatim; where
> it is about Godot internals we replace it with the browser equivalent.
>
> **Read order:** this charter first (the lens). Then
> `MODEL-BROWSER-WASM-RUNTIME.md` (how the substrate actually
> behaves — read it first for any leak/lifetime/persistence question), then
> the forward navigation surface and the mode/config/posture grounding this
> charter sits on.

---

## 0. The reframe in one paragraph

"We are building an operating system, not an application" is literal here,
not metaphor — the entity-core papers (DEOS / Paper 7) already say it: handlers
are processes, the tree is a filesystem, extensions are kernel services,
capabilities are the authorization surface. We are an **L5 application** on
that distributed OS. But unlike Godot, our app does not run on a native
toolkit — it runs **inside a second OS we did not write and cannot change:
the browser**. The browser is a real userspace operating system for the web
sandbox: the event loop + `requestAnimationFrame` is its scheduler, the DOM
is its display server, the Web APIs are its kernel services, Web Workers are
its processes, `postMessage`/`MessagePort` is its IPC, OPFS/IndexedDB/
localStorage are its persistent stores, and WASM linear memory + the JS GC
heap are its **two address spaces**. The discipline is to recognize this
**double sandwich**, name each layer's contract precisely, and stop drifting
between "we are a UI toolkit user" and "we are an OS builder." The web
platform's hard constraints — non-deterministic GC, the single frame loop,
the WASM↔JS boundary, opaque storage durability, per-origin isolation — are
not annoyances to paper over; they are the substrate's contracts, and every
one of them has already bitten us (§3). We name them or we ship a pile.

---

## 1. The double-sandwich substrate

```
┌───────────────────────────────────────────────────────────────────────┐
│ L5 — Dom (this repo)                                                    │
│      WindowManager, DOM views (render_dom), Action dispatch, DomCtx,    │
│      WindowWatch reactivity, app_paths namespace, persistence boundary  │
├───────────────────────────────────────────────────────────────────────┤
│ L4 — SDK shared patterns (entity-shell, GUIDE-ENTITY-WORKBENCH-APP)     │
│ L3 — entity-sdk facade: Peers router (Vec<Sdk>, peer_routes),           │
│      PeerManager / WorkerPeerStore, PeerContext, subscription L1 prims   │
│ L2.5 — substrate-bridge extensions (tree, content, sub, continuation,   │
│        query, revision, history, …)              ← THE DEOS KERNEL      │
│ L2  — SYSTEM-COMPOSITION                                                 │
│ L1  — core protocol (EXECUTE, capabilities, primitives)                 │
│ L0  — algorithm library (CBOR/ECF, SHA-256, Ed25519)                    │
│   ↑ this entire stack runs INSIDE our WASM module(s) — main thread      │
│     (Direct arm) and/or dedicated Web Workers (Worker arm, per peer)    │
├═══════════════════════════════════════════════════════════════════════┤
│ BROWSER — userspace OS for the W3C sandbox                              │
│   scheduler ............ event loop + microtask queue + rAF tick        │
│   display server ....... DOM + CSSOM + Shadow DOM (style isolation)     │
│   kernel services ...... Web APIs (storage, crypto.subtle, WebSocket,   │
│                          BarcodeDetector, structuredClone, …)           │
│   processes ............ Web Workers (boot worker + per-backend workers)│
│   IPC .................. postMessage / MessageChannel / MessagePort     │
│   persistent store ..... OPFS · IndexedDB · localStorage (+ in-memory)  │
│   address spaces ....... WASM linear memory (deterministic) ‖           │
│                          JS GC heap (non-deterministic)                 │
│   the wire ............. structured clone + transferables               │
├───────────────────────────────────────────────────────────────────────┤
│ HOST OS (Linux/Wayland here) — reached only through the browser, OR     │
│   through Tauri's WebKitGTK WebView + native src-tauri backend (IPC)    │
└───────────────────────────────────────────────────────────────────────┘
```

**Two userspace OSes, stacked.** We sit at L5 and ride both: the entity-OS
kernel (L0–L2.5, which *we host* inside our own WASM) and the browser (which
*hosts us*). The host OS we touch only through the browser, except in Tauri
where `src-tauri/` reaches it natively for backend peers.

**This is the one substitution from Godot's reframe.** Their middle OS row
was "Godot 4 — MainLoop / Servers / RIDs / SceneTree / autoloads / signals."
Ours is "Browser — event loop / Web APIs / Workers / postMessage / OPFS / two
heaps." Every discipline that lives at L0–L4 transfers verbatim (same kernel).
Every discipline that lives in the substrate row is **re-derived for the
browser** (§ D12–D16).

**The payoff is the same: it ends a class of confused conversations.** An
ambiguous "is this X-side or Y-side?" becomes answerable by *which layer*:

| Vague question | Becomes |
|---|---|
| "Store this in a Rust field or the tree?" | "Is this L5 session scratch or kernel state?" |
| "L0 `store()` or L1 `get()/put()`?" | "Internal bookkeeping, or could another peer observe it?" |
| "Hold this `Closure` or `forget()` it?" | "Which heap owns it, and what's the drop path?" |
| "Run this on the main thread or a Worker?" | "Which browser process should own this peer's SDK?" |
| "Is this freeze a substrate bug?" | "Which layer's contract did we violate?" (§3, AP6) |

---

## 2. The canon we inherit from (method, not copy)

Godot mined fifty years of OS design (Plan 9, Inferno, seL4, Fuchsia, BeOS,
Genode, NixOS, Urbit; X11/AppleEvents as negative examples) and kept the
rules that **converge across all of them**: bounded interfaces,
capability-typed handles, owned/reversible state machines, declarative
composition, per-principal namespaces, the kernel survives misbehaving apps.
Those are entity-OS-layer rules — they transfer to us unchanged (D1–D11).

**Our substrate adds a second canon Godot never had to read: the web
platform.** The convergent rules of the browser/WASM runtime canon —
distilled from the engines and frameworks that fought these exact battles —
give us D12–D16:

- **V8 / SpiderMonkey GC + WASM linear-memory model** → two address spaces,
  one deterministic and one not; the boundary is where leaks live. → **D12**.
- **wasm-bindgen / Emscripten FFI discipline** → `Closure` ownership, the
  "JS GC of a wrapper does not run Rust `Drop`" rule. → **D12**.
- **The single-threaded event loop + rAF render contract** (every browser
  game/engine loop) → one frame loop, never let a frame kill it. → **D13**.
- **Service-Worker / Worker / `MessagePort` process+IPC model** → per-peer
  process ownership, explicit port lifecycle, transferables move not copy. →
  **D14** (and underlies the arm model, D15).
- **The storage canon (OPFS / IndexedDB / Cache API / localStorage)** →
  durability is per-store and per-engine, fallbacks are silent, "what
  survives a cold return" is a design property not an accident. → **D16**.
- **Elm/React reconciliation discipline** (subscribe to derived state, render
  is a pure function of state, no manual change-detection) → already ours
  (WindowWatch, no hashing) — see §6 "what stays."

The move is the same as Godot's: **survey the canon, keep the convergent
rules, attribute each to its source, map each onto a named seam in our code,
turn each into a review question.** We are not inventing — we are inheriting.

---

## 3. The disciplines

Eleven inherited from the entity-OS layer (D1–D11, Godot's set, re-grounded
in *our* enforcement points and *our* bugs), five native to our substrate
(D12–D16). Each is **an invariant the code obeys, not a strategy**. Each has
a **WHY** (with canon/incident provenance) and a **HOW** (with at least one
concrete enforcement point — a file, a lint, or a test gate). A discipline
with no enforcement point is theater.

Disciplines are **promoted on evidence, not speculation.** D12–D16 are
promoted because each names a bug class that has *already shipped* in this
repo (cited inline). New disciplines start as **Pending** until a bug earns
them.

### Inherited from the entity-OS layer (transfer verbatim from Godot)

**D1 — Use the kernel; stop reinventing what extensions provide.**
*Why:* the substrate-bridge extensions run inside our process; routing a
capability to its native service is "using infrastructure we already pay
for." We use ~30% of the SDK surface (`[[feedback_sdk_is_the_substrate]]`).
*How:* reactivity → subscription (already done: WindowWatch); audit →
history; versioning → revision; indexed lookup → query (not client-side
filtering); long-running ops → continuation. *Off-kernel (stays L5):*
per-frame UI scratch, DOM composition, input, theme.

**D2 — L1 dispatch is the default; L0 is the back door.**
*Why:* `ctx.store()` bypasses the capability check and dispatch chain; "every
`store()` call is a visible opt-out from the security boundary" (AGENTS.md).
*How:* L0 reserved for render-loop reads + boot bootstrap + internal session
scratch no peer will observe. Anything observable (selection, layout,
settings, roster) goes L1.
*Enforcement (2026-11-22, `B-165`):* `tests/escape_hatch_budget.rs`
`the_kernel_is_reached_only_where_budgeted` — every shipped file under `src/` and `src-tauri/src/` that
reaches under the SDK (`.peer_shared(`, a kernel peer's `.shared()`, raw `content_store.put(`, raw
`location_index.`) is named with its reason; test modules are stripped and a new reach turns it red
(falsified three ways: after a test module, inside one, in shipped code). The three writer roads the
2026-11-20 note listed (`writer_handle(_for)`, `seed_write`, `dispatch_remove`) are dispatched on both
arms since `B-178` step 5, so they are L1 and not counted. ⚠ **Not covered:** `.store()`, the L0 sync
read a render draws from — legitimate by this entry's *How*, and the operator-class half is `B-166`.

**D3 — Capability-typed dispatch (surface now, even permissive).**
*Why:* seL4/Fuchsia invariant — every privileged op needs a named cap;
retrofit is cheap now, hard later. *How:* keep the held-cap set explicit on
dispatch; fail closed. (Today every check passes; the surface is the point.)
Relevant live drift: worker-arm `subscribe` returning `CapabilityDenied` for
`system/*` (handoff §6.C) is the cap surface tightening upstream — we must
hold the cap to observe our own `system/*`.

**D4 — Bounded interfaces; one channel does one thing.**
*Why:* the anti-pattern is one channel conflating concerns (X11, AppleEvents,
a global "tree changed" broadcast). *How:* `Action` carries only actions;
selection goes through the panel-selection-source sink
(`[[project_panel_selection_source_design]]`); tree changes go *per-prefix*
through `ctx.store().subscribe`, never a global broadcast. The Phase-4 removal
of `compute_legacy_hash` was this discipline; do not reintroduce a global
generation snapshot.

**D5 — Declarative composition; boot deps are declared, not folk knowledge.**
*Why:* ordering bugs are dependency-graph violations without a graph.
*How:* boot order (`EntityApp` construction, worker spawn, broker
registration) should declare what it requires and fail loud on a missing dep,
not silently at first use. The worker init-message race
(`[[project_worker_init_race]]`) is what this discipline prevents.

**D6 — Per-host namespaces, formalized.**
*Why:* Plan 9 — namespace is per-process, lookups local, cross-namespace
access is an explicit mount. *How:* `app_paths` owns the `app/entity-browser/…`
namespace (never bake it into the SDK); windows bind by `peer_id`; the full
qualified path (with peer_id) IS the data model — never strip it.

**D7 — The kernel keeps working when applications misbehave (and vice-versa).**
*Why:* the cardinal OS rule, with a symmetric prime — the app also doesn't
assume the kernel rescues it. *How:* a panicking window must not freeze the
app (→ D13, our #1 violation, AP3); every `subscribe` unsubscribes on window
close (WindowWatch drop); every push has a matching pop. The browser will not
clean up after us.

**D8 — Trust the spec; surface drift, don't normalize it.**
*Why:* the multi-impl ecosystem coheres only if every layer's contract holds;
unspecified-but-observed behavior is drift to flag, not contract to bake in.
*How:* read code *against* spec; file dated `QUESTIONS-FOR-ARCHITECTURE`
entries (observation / spec-reading / hypothesis / what-we-did-meanwhile /
ask); **don't stall** — record a working position and proceed. Cite the
canonical source with file:line and a *type* (`[[feedback_cross_repo_citations_need_type]]`).
Its failure mode is AP6 (borrowed framing).
*Amended 2026-08-18:* **"surface" includes the OPERATOR surface**, not only the
wire. A usage string, a `--flag` spelling, a refusal message, a make-verb name and
a default output path each state a contract, and each can drift out of agreement
with the code behind it — three of one audit's ten findings were exactly that, and
one of them meant *following the printed help could not succeed*. Its failure mode
here is **AP25**. Corollary earned in the same pass: a *stale doc comment* is
surface drift too — twice we found a **refuted** finding still asserted in a module
whose sibling already carried the correction.

**D9 — Accounting: nothing accumulates that we didn't choose.**
*Why:* Godot shipped 28 phantom resources at 104/104 green; the user's frame:
*"every block of memory, every bit that goes through the system… nothing
accumulates, we know it, and when it does we know why and it's because we
chose it."* For us this has **three halves** (we own three address spaces of
state):
- *D9-runtime (the two heaps):* see **D12** — every `Closure`, DOM listener,
  `Rc`/`Arc` cycle, and cache has a documented drop path.
- *D9-persistence (the tree we write):* every persisted entity has
  **writer (single owner) / reader-at-boot / GC-story** OR a recorded
  exemption. "Our cleanup is the only cleanup" — the store does not auto-GC.
  The OPFS-tombstone delete path is this discipline working
  (`[[project_persistence_offline_wipe_bug]]` is it failing — AP8).
- *D9-router (per-peer caches):* `peer_routes`, per-peer Worker SDKs,
  connection pools, control ports, WindowWatch tables each need an eviction
  call at the peer/window-close seam. `unregister_peer` in the delete path is
  the hook — verify it is *actually called* (a defined-but-uncalled hook is
  AP9).
- *D9-residency (**candidate**, 2026-11-15): what the tab holds in memory is a function of what is OPEN.*
  Not of what the profile has stored, how many apps have run, or how long the tab has been up. The store's
  durable copy is on disk. An in-memory copy is a cache with a stated bound, and **a transient peak is a
  session-long cost** because WASM linear memory never shrinks (`MODEL-BROWSER-WASM-RUNTIME` §3). First
  incident (`B-153`): `IdbStore` mirrored every entity, so a reload after deleting 200 MiB held the same
  306.6 MiB as one after keeping it, and a 40-file upload stopped at the 512 MiB ceiling. **Enforcement:**
  `make memory-probe` / `make memory-probe-apps` (`tools/e2e/memory-probe/`: delete+reload ≈ boot; repeated app opens flat),
  the e2e `a_large_file_comes_back_from_disk_after_a_reload` (⚠ `assert_no_sync_large_reads` was **deleted**
  2026-11-19 with the synchronous `get` it caught — `2402c416` — and is no enforcement point now), core's `opfs_browser.rs`
  `boot_reads_headers_not_bodies` (opening a 48 MiB journal grows wasm memory < 8 MiB), the Worker arm's
  `a_large_file_comes_back_from_disk_after_a_reload_on_the_worker_arm` (the worker's own `MemoryStats`), and the soak gate of
  `PLAN-2026-11-15-a-BOUNDED-MEMORY-…` §P6. Ratify on a second incident in a different shape.

**D10 — Real-loop coverage. Green tests ≠ a working app.**
*Why:* the Content Site freeze (§AP3/AP4) was invisible to 331 native + 17
peer-integration + Worker-e2e green, caught only by driving the real Direct
build (handoff §1). "Internal signals lied; external evidence did not."
*How:* load-bearing changes need (1) **cross-reload** coverage (boot → act →
reload → assert state respects each store's contract); (2) the right
**startup mode** (Direct-browser is currently e2e-blind — handoff §5); (3) the
right **WebView runtime** (Firefox-green ≠ WebKitGTK-green —
`[[feedback_test_each_webview_runtime]]`); (4) **exercise the feature**, not
just spawn the window (`[[feedback_e2e_must_exercise_new_features]]`).

**D11 — Inventory-boundary declaration (meta-discipline).**
*Why:* "inventory-driven audits find what's in the inventory." *How:* every
audit/review names what's in scope AND what's explicitly NOT; the close
carries the un-inventoried domains forward; a finding from outside the
boundary extends the boundary next time.

### Native to our substrate (the browser canon — Godot never needed these)

**D12 — Two-heap accounting: WASM memory is deterministic, JS is not.**
*Source:* the V8/SpiderMonkey GC model + wasm-bindgen FFI discipline.
*Why:* Rust `Drop` runs deterministically inside WASM linear memory; anything
reachable from JS (a `Closure`, a retained `JsValue`, a DOM handle) lives on
the GC heap and is reclaimed non-deterministically — or never. **`Closure::forget()`
is a permanent leak (AP1);** JS GC of a wrapper does **not** run Rust `Drop`
synchronously, so never rely on it for cleanup.
*How:* every `Closure` is stored in `DomCtx.closures` and freed on DOM rebuild
— never `forget()` (AGENTS.md anti-pattern, enforced by the `DomCtx` helpers
`on_window_event`/`on_action`/`listen`). Break `Rc<RefCell>` / JS↔WASM cycles
with `Weak`. This is D9's runtime half, promoted to its own discipline
because the substrate makes it load-bearing. *Enforcement:* grep for
`Closure::forget` and `.into_js_value()` in non-test code → must be zero or
annotated.

**D13 — Frame-loop integrity: no window may kill the rAF loop.**
*Source:* the single-threaded event-loop + rAF render contract every browser
engine obeys. *Why:* there is exactly one frame loop (`main.rs:241-273`); a
panic in `app.frame()` unwinds past the reschedule (`main.rs:268-272`) and the
app freezes forever while DOM events keep firing — which is *precisely* why
the Content Site panic masqueraded as a connect/timing failure for hours
(AP3). A current `try_borrow_mut` guard (`main.rs:252-257`) catches the
stuck-borrow cascade but **not** a raw panic in `frame()`, and under the
dev/abort panic profile (`panic = "unwind"` is release-only, `Cargo.toml:230`)
the panic is fatal regardless.
*How:* the frame loop must be panic-resilient — reschedule *before* the
fallible section, and/or `catch_unwind(AssertUnwindSafe(..))` under a
dev-profile `panic = "unwind"`, logging **loudly** (error level, distinct
marker; the panic hook still fires so the e2e `count_panics` still catches it).
**Never silently swallow** — a frozen-but-logging app is recoverable, a silent
limp is worse than a crash. *Enforcement:* handoff §6.A; the fix is roadmap
node C1 (release blocker).

**D14 — Worker/IPC discipline: processes and ports have explicit lifecycle.**
*Source:* the Worker + `MessagePort` model. *Why:* a Worker lives until
`terminate()`; a `MessagePort` is registered/unregistered explicitly;
transferables *move* (the sender loses them); the init message can race the
worker's `onmessage` install (`[[project_worker_init_race]]`). *How:* every
peer in an attached Worker registers against `xworker_broker` on attach and
`unregister_peer`s on delete (the cross-Worker reachability work); the loader
buffers init messages and replays after wasm init; each per-peer connector
bakes in its source identity (no closure-capture). See the transport-stack
table in `IMPLEMENTATION-ARCHITECTURE.md`.

**D15 — Arm-correctness: never decide a per-peer arm from the primary.**
*Source:* our own multi-SDK router (`[[project_peer_sdk_arm_model]]`) — a
browser-substrate consequence (Direct = main thread, Worker = a browser
process). *Why:* the arm is **per-peer**, decided by the *target* peer's
owning SDK; Direct-only APIs (`sdk()`, `peer_shared`, sync `delete_peer`) brick
the Worker arm when reached unconditionally. This is the **footgun class** that
froze the app (AP4). *(The worst offender, `peer_context_or_default` — which
`panic!`ed on Worker AND silently fell back to primary — has been deleted,
closing it at the type level.)*
*How:* decide the arm from the bound peer's
`peer_context` (`Some` only on Direct, `peers.rs:378-384`), never from the
primary via `as_direct().is_none()`. Twin lifecycle ops route by the target
peer's SDK. *Enforcement:* grep all non-test callers of the Direct-only APIs;
each must be Direct-only by construction or arm-guarded (roadmap node C2,
release-blocker audit). Consider converting the `panic!` arms to
`Result`/`Option` so misuse is a compile/graceful error, not a freeze (D-track
refactor).

**D16 — Persistence-durability honesty: know what survives, where, and the fallback.**
*Source:* the OPFS/IndexedDB/localStorage storage canon. *Why:* durability is
per-store and per-engine and **fails silently**: WebKitGTK ≤2.52 lacks
`WorkerNavigator.storage` so worker-OPFS silently in-memories (→ Tauri forced
Direct, `[[project_tauri_webview_strategy]]`); a hard refresh while the server
is unreachable currently *wipes* local state (`[[project_persistence_offline_wipe_bug]]`,
AP8); browser-mode tree persistence is in-memory only today (localStorage
holds keypairs only). The operator's acceptance test is the **cold return**:
leave, come back three weeks later, and find the work still
there. *How:* for every store we touch, document
durability + fallback + the cold-return story (`MODEL-BROWSER-WASM-RUNTIME`
§3 and invariants 14–16 — there is no separate §persistence section);
**the store contract** this repo builds on, three rules: *a write is kept before
it answers*; *a failed write leaves nothing applied* (`507`/`500`); *an error is
not absence* (D27's amendment). Stated for a reader in `IMPLEMENTATION-ARCHITECTURE`
§Storage & durability; never gate work on a false "WASM has no filesystem" claim — OPFS/
IndexedDB *are* filesystems (`[[feedback_wasm_has_filesystem]]`); persistence-
sensitive code is tested in **each** WebView runtime (D10).
- *D16-open (**candidate**, 2026-11-15): a failed store open boots the profile EMPTY, so nothing derived or
  optional may fail it.* `EntityApp::new_wasm` answers a failed `IdbStore::open` with an ephemeral peer: an
  empty-looking profile and the *not saved* banner, the data intact on disk and unreachable. Two pre-ship
  incidents in one feature (`B-153`), two shapes: an index **schema version bump** (a rollback build's open fails
  `VersionError`; caught in the build, `memory/boot-and-availability`), and an index **write failure** propagated
  out of the boot reconcile (a full disk on the cutover; caught in the audit). Rule: on the open path, a failure in
  anything that can be rebuilt degrades to working without it, says so (`BootReport`, `FlushHealth`), and is
  repaired at a later boot. **Enforcement:** core `core/store/tests/idb_cases/mod.rs`
  `a_failing_repair_write_at_boot_does_not_fail_the_open` (renamed by core `4ba0d9d`). ⚠ **One point, not two:**
  its partner `an_unreadable_index_is_rebuilt_at_this_boot` was **deleted** by core `acc3174` (11-16, the
  one-database layout) — the *"re-checked 2026-11-20"* this line carried was wrong; `tools/enforcement-lint.py`
  found it 2026-11-22 (g). ⚠ The one-database layout (headers in the same transaction as entities) may have removed
  the class; ask before ratifying. Ratify on a shipped incident, or on a third shape.

**Pending:** D17 (Application Knowledge — the model→output→renderer/T3
discipline as a first-class rule once we re-confirm where it pays off).
D18 (**candidate** — *One owner of truth per runtime resource; surfaces project
it, never mirror it.* A runtime resource's authoritative state — connection
liveness = the pool / the kernel `system/peer/status` entity — has exactly one
home; UI and app state *derive* from it, never keep a parallel event-sourced copy
that can disagree. Generalizes "state lives in the tree, not parallel structures"
+ D9-router from persisted to **runtime** resources. First incident:
`AUDIT-CONNECT-PEER-FILETRANSFER-2026-07-14`; ratify on a 2nd, different-shape
incident).
D22 (**candidate** — *Frame-loop panic resilience is per-loop, not just the rAF
loop.* D13/AP3 were written for `main.rs`'s single rAF loop; the `app_host` tick
clock is a **second** long-lived rendering loop — a `spawn_local` future — whose
panic (a debug-build overflow in the synchronous evaluator) unwound the task and
froze the board with no marker, the AP3 shape the discipline's letter didn't
name. Rule: *every* long-lived driving loop (rAF, tick, any repeated-render
`spawn_local`) owns a `catch_unwind` + visible-fault + recover/stop contract, not
only the one in `main.rs`. First incident:
`AUDIT-L5-COMPUTE-HOST-FOUNDATION-2026-08-01` #1 — fixed via
`program_host::host::guarded`; ratify on a 2nd loop repeating the shape).
D23 — **ratified 2026-08-27**, on the terms it set for itself; see the entry below.

**D19 — Every user-facing string goes through `t(key)`.** The string twin of
"theme via tokens" (raw English → a message key → the catalog, just as raw hex →
`var(--token)`). *Source:* `DESIGN-I18N-L10N.md` §9. *Why:* a hardcoded literal
is un-translatable and invisible to the locale switch — the exact shape colors
had before the token layer. *How / enforcement:* `crate::i18n::t()` is the one
string surface; `tools/i18n-lint.sh` (baseline-ratcheted, in `make lint`) gates
new raw literals in **anchored UI-emitting positions** (component label/title
args, `set_text_content`) — opt-in-anchored, not opt-out (most `format!`s are
URIs/CSS/diagnostics, not prose). **Gate is LIVE as of i18n P1**; the invariant
is *realized* incrementally as the P4 extraction ratchets the baseline to 0 —
so this stays **Pending→active** until the surface is fully migrated.

**D20 — Layout uses logical properties, not physical `left`/`right`.** The
direction twin of D19. *Source:* `DESIGN-I18N-L10N.md` §3.3, §9. *Why:* `dir`
has exactly two values (`ltr`/`rtl`, the non-string primitive — twin of a
theme's `scheme`); physical CSS (`margin-left`, `text-align:left`, `float`)
silently breaks RTL, and the app renders into a shadow root where `dir` must sit
on the host (finding 2). *How / enforcement:* `margin-inline-start` / `-end`,
`padding-inline-*`, `border-inline-*`, `text-align:start`/`end`; `dir` driven
onto the shadow host + `<html>` by `i18n::install_lang_dir`. **ACTIVE as of
i18n P3** — the atom layer + all 47 physical-direction sites are swept to
logical, and `tools/i18n-lint.sh`'s `phys` metric (in `make lint`) holds every
file at 0 (a new physical prop fails the gate). *Residual, NOT yet gated:* bare
`left:`/`right:` absolute-position insets are ambiguous (symmetric
`left:8px;right:8px` is dir-neutral) — the pseudo-locale (`en-XA`) visual pass
catches the directional ones (e2e asserts the shadow tree computes
`direction:rtl` under it). A full visual RTL sweep across every window is the
remaining manual check (`make tauri-run` with `en-XA`).

**D21 — L5 app compute runs behind the iframe boundary, in its own ephemeral
peer — never on the system peer.** *Source:*
`EXPLORATION-L5-APP-HOSTING-UNIFICATION` (P1/P2),
`REVIEW-L5-APP-HOSTING-BROWSER-2026-07-23`. *Why:* an "app" is a choice of
payload × isolation × contract; a WASM-entity-peer payload must be *isolated*
(P2) so a mount can't reach the system peer's tree or keys. The compute POC's
generic host first ran in the primary peer (a named scope gap); the L5 path
relocates that *same validated host* into a sandboxed inner peer, and the host
stays **blind to the payload** — it boots an app, the app emits state, the host
persists it (P1). *How / enforcement:* the payload boots via
`?app-host=<program>` (`app_host::run` — a lean ephemeral `Peers::new_direct()`,
no roster, no durable storage, branched in `shell::app::start::start` before any
window-manager), hosted through the entity-apps ③α iframe (`dom::games`
`AppDelivery::Src`); e2e Phase 2h.2c asserts Life advances *inside the iframe-peer*
and the outer host persists its evolving state. **The sandbox is trust-tiered
(`dom::games::render_player`):** a **third-party JS app bundle** stays
`sandbox="allow-scripts"` (opaque origin — no reach into our origin/storage); an
**L5 app** is OUR own stripped browser-rust and gets `allow-scripts
allow-same-origin`, because the trusted payload must load its own multi-MB wasm and
an opaque origin fights that on **both** substrates — the browser CORS-gates the
`Origin: null` fetch, and Tauri's `default-src 'self'` never matches an opaque
origin (so the wasm glue is CSP-refused). Same-origin is safe *here*: the payload is
our code and its inner peer is memory-only (opens no IndexedDB). When L5 hosts an
**untrusted** app, this returns to opaque origin behind the sub-peer capability
model (`PROPOSAL-SUB-PEER-ISOLATION-MODEL`, DRAFT) — and *then* the opaque-origin
facts re-apply (already smoked, so they are on record): a `src`-served bundle carries
`Origin: null` and needs `Access-Control-Allow-Origin` on the browser dev/CDN server,
and under Tauri needs a custom ACAO-adding asset protocol **plus** the serving origin
in `script-src` (Tauri's `security.headers` refuses `Access-Control-Allow-Origin`, and
`'self'` never matches an opaque origin). **Two facts that stay true regardless:**
(1) `srcdoc` cannot carry a multi-MB wasm — L5 apps load by **`src`** (G1); (2) the
inner peer MUST be ephemeral — its state round-trips to the host (P1), so persistence
lives with the host, not behind the boundary. **Input is captured IN the iframe, never
across ③α:** the L5 payload is a focusable document running its own inner peer, so a
shape-bound keyboard driver (`app_host::input`) captures keydown/keyup on the payload
window and writes the input-port entity straight to the inner peer
(`host::input_future`) — the host still sees only `state` emissions and stays blind (P1).
The driver is the input mirror of the display driver — **program-blind, shape-bound**: the
entity's field name comes from the program's SEED (`shapes::input_field_name`), and the
value mapping is per shape (`direction`: arrows→`DIR_*`; `key-set`: a held-key bitmask,
its key→bit table composed from the program's OWN `scene.keymap` bit↔action map — never a
hardcoded binding). Display is likewise multi-shape: `display-list` (inline **SVG**
`<polygon>`s in a world-sized `viewBox` — DOM-native vector, not a canvas path; `scene.wrap`
seam-tiling is a noted follow-up) and `text` (a `<pre>` grid — kept in the vocabulary/driver
set but with **no current program exemplar**). Display presentation is DECLARED, not guessed,
the same lesson as the input roles (`RESPONSE-DISPLAY-RENDERING-AND-TEXT-REBIND`): a
`display-list` port declares **`scene.render`** ∈ `fill|stroke` (default `stroke`, so vector
games are unchanged) and reserves **`kind 0` as background the host MUST NOT draw**
(`build_display_list_svg` reads the render intent → filled coloured cells vs coloured
wireframe, and skips kind 0). **ACTIVE (browser + Tauri), three programs:** Life
(`display-list` `fill`, no input), Snake (`display-list` `fill` + `direction`) and Asteroids
(`display-list` `stroke` + `key-set`) — all pure-builtin (declare no `imports`, so they run on
wasm; the `compute/apply` stub gates only import-bearing programs). **Life/Snake were rebound
`text` → `display-list`** — a `<pre>` is a terminal in a GUI host, so the fix was the *shape*
(a filled grid of cell quads, Snake's head its own kind), not a glyph pass; the projections
are *dense* (a quad per cell, empties as kind 0), which is exactly why skipping kind 0 is a
required part of the contract, not an optimisation. e2e Phases 2h.2c/2h.2d/2h.2e assert each
advances behind the boundary (2h.2c also asserts Life paints a *filled* grid with kind-0
skipped), and 2h.2d/2h.2e deliver a real keydown into the same-origin sandbox and read the
payload's `data-app-host-input` D13 surface back (the boundary-crossing capture path the
native oracle test cannot exercise).
**The clock loop shares the parent's main thread.** A same-origin L5 iframe runs on the
*same* main thread as the outer app, and the compute evaluator is **synchronous** — so a tick
that overruns its budget blocks the outer UI (paint + input), and a build with an unoptimized
evaluator makes it visible (Asteroids felt sluggish until `entity-compute` was opt-level'd in
the dev profile, matching the crypto crates). The tick loop therefore (a) schedules by
*rate*, not by sleeping a full interval on top of the work, and (b) always yields a fixed
`MIN_YIELD_MS` floor so a heavy/slow tick can never starve the shared thread. Per-tick work is
surfaced as `data-app-host-tick-ms` (D13). The structural fix for heavier programs is a
Worker-hosted inner peer (the app's own Worker arm), still parallel.
**The named scope gap is now CLOSED — there is one honest "run a program" path.** The
Programs window (`views::programs`) was the last surface still mounting the generic host on
the *primary/system* peer (`text`-only, the original POC). It is now a **launcher**: it
lists the built-in `EMBEDDED_PROGRAMS` and, on select, runs the chosen program behind the
L5 boundary via the *same* `dom::games::render_player` + `AppDelivery::Src(?app-host=<key>)`
delivery — no compute on the system peer, and all three programs (not just `text`-shaped
Life) are reachable in production, not only under the e2e-only `demo-apps` fixture. The
window is **kept, not retired** — it is the "entity native programs" top-level surface where
user / entity-native programs running in local peers will later live — but its run action
never touches the system peer. Admission is enforced at the boundary: `app_host::run_program`
renders a **visible** refusal into the payload for a program binding a shape the host doesn't
drive (D13 — no blank iframe). e2e Phase 2h.3 now asserts the redirect (tile click →
sandboxed `app-host=<key>` iframe, no Install/Start/tick surface, Back → grid); the program
*running* behind the boundary stays covered by 2h.2c/d/e. The system-peer mount machinery
(`Mount`/`MountStatus`/install/start/tick loop) and the dead card renderer are gone; only the
shape drivers (`dom::programs::{text_driver,display_list_driver}`) survive, shared with the
app-host.
**Input is MULTI-SOURCE now — one target, many sources.** The write side of the `(role, shape)`
input ABI is a source-/boundary-agnostic `program_host::input::InputTarget` (owns a port's
encode context + its per-shape live state — the held-key mask for `key-set`), driven by
modality-neutral verbs (`set_direction`, `press`/`release`) and delivering via a
context-injected closure. A **source** translates its events into those verbs; the target stays
program-blind (action↔bit is the program's `scene.keymap`). Two sources ship today, both behind
the L5 boundary and both sharing ONE `Rc<InputTarget>` per port (so a keyboard key and an
on-screen button feed one mask, never two racing copies): the **keyboard** source
(`app_host::input` — keydown/keyup on the payload window) and the **on-screen pointer** source
(`app_host::onscreen` — a D-pad for `direction`, a button per program-declared action for
`key-set`, program-blind and shape-bound like the drivers). The on-screen pad is a
**corner-anchored virtual-gamepad HUD** (`position:fixed`, `vmin`-clamped touch targets with a
≥44px floor, movement/actions in opposite bottom corners, a ⇄ handedness swap). Its **default
visibility follows the device** — shown on touch, hidden on a precise-pointer+hover desktop
(`@media (hover:hover) and (pointer:fine)` on `data-mode="auto"`) — but an **always-present 🎮
chip** overrides either way, so a wrong device guess costs one tap (the reason a media query is
acceptable here where a whole-feature device *sniff* would not be). The earlier "show on every
surface" default was a workaround for the headless-`pointer:none` e2e trap (a green-≠-works F6
risk); the e2e now **force-shows via the chip** instead of assuming a default, so the real
default can follow the device without the test papering over it. **Stuck-key guard**
(`InputTarget::release_all` on window `blur` / document `visibilitychange`, the design §200 guard)
clears the held mask when focus leaves so a held key can't latch forever. e2e 2h.2d/2h.2e drive
BOTH sources into the same target across ③α (keyboard `right`=2 **+** on-screen `fire`=8 → one
shared mask `keys:10`) and assert the blur guard clears it (`keys:0`). The host now presents ONE
**standard controller**, not app-shaped chrome: a `key-set` port's manifest-declared control ROLES
(`program_host::controls`, the Rust mirror of workbench-go `ParseKeymap`) split into *directional
axes* (rendered on the one d-pad, momentary press/release — simultaneous presses OK, so Asteroids'
rotate+thrust work) and *discrete actions* (glyphed buttons, label/glyph from the manifest). So
Asteroids, re-declared, is a d-pad (left/right/thrust) + one 🔥 Fire button — the same controller as
Snake's `direction` d-pad, not four bespoke buttons (e2e 2h.2e asserts axes-on-d-pad + glyphed
action). The last host-owned guess `KEY_ACTIONS` (physical key → *semantic action*) is **retired**
for a program-blind **keyboard-position convention** (arrows/WASD → axis positions, a fixed key row
→ actions in bit order — the host names no app control). This was a cross-implementer contract
(`PROPOSAL-GENERIC-HOST-INPUT-DEVICE-MODEL.md`), **accepted** by workbench-go
(`RESPONSE-GENERIC-HOST-INPUT-DEVICE-MODEL-2026-07-24.md`: role hints + Asteroids re-declaration
landed, and the browser regenerated its bundled manifests from that). Three items stay open for
**arch** to ratify into the shape spec (RESPONSE §5): the standard action vocabulary + default
glyphs, the keyboard-position default (so every host agrees — the browser's is provisional), and
the action-button overflow policy.
The Life/Snake/Asteroids `demo-apps` tokens were dropped (they duplicated the production
`EMBEDDED_PROGRAMS`); the Programs launcher is the single "run a program" surface, and e2e
2h.2c/d/e launch through it.
**Program chrome splits program-owned STATE from generic host CONTROLS** (the operator's
"game modes are broken — every restart I have to leave the app; need a menu/reset and a
score"; RESPONSE-PROGRAM-CHROME-STATUS-AND-RESET). The diagnosis was that nothing was broken —
`Host.Restart` (reseed-to-state₀) always worked; the program view just had no chrome, so the
only reseed was leave-and-re-mount, and the program's score never reached a renderer. The fix
is one clean split, and it is the SAME "declare it, don't infer it" lesson as the input roles
and the render intent:
- **Score/state is PROGRAM-OWNED.** A program that wants a readout declares a SECOND output
  port, `status` (shape `text`, formatted in its OWN compute projection — `LEN 003 ▶` /
  `SCORE 00000 ▶` / `POP 0042 ▶`); the host relays it blind via the same `text_driver`, exactly
  as it relays the display board. The host never learns what a "score" is; because the bytes are
  formatted in the tree, every renderer (browser, Avalonia) shows byte-identical output —
  consistency by construction. This also gives the `text` shape its real exemplar back (a status
  line, not a game board) after Life/Snake moved their DISPLAY to display-list. The status port
  shares the `display` role with the board, so `descriptor::{display_port,status_port}` tell them
  apart by NAME, not order. Every program's oracle now carries a per-tick `status` hash, so the
  cross-impl gate verifies the projection tick-for-tick (`oracle_tests`).
- **Reset (↻) and pause (⏸) are GENERIC host controls**, not program inputs: reseed-to-state₀
  and clock-gating need zero program knowledge, so `app_host` presents the same two for EVERY
  program (even input-less Life). The tick loop owns the peer, so the buttons only set shared
  flags (`paused`/`reset`); the loop performs the reseed (re-rendering AND re-emitting state₀ so
  the host observes the reset across ③α) and gates the clock. A reset is now a button, not a
  re-mount.
The host stays generic: it iterates the output ports and captions the one named `status`; it
never computes a score, and `run_program` mounts the controls before any input port. e2e 2h.2c
proves all three (status caption renders `POP … ▶`; pause freezes `data-app-state-seq`; reset
while paused bumps the seq past the frozen baseline — nothing else can advance a paused sim).
**Meta-chrome sits AROUND the board, not over it** (the operator's "un-crowd the layout" —
settings floating over the play area is noise). Only the **thumb pad** overlays the board (the
mobile gameplay convention). The *settings-y* chrome — the reset/pause `.ah-hostbar` **and** the
🎮/⇄ input chips — moved out of `position:fixed` corners into ONE slim normal-flow bar
(`.ah-chrome`, `space-between`: host controls at the leading end, input chips at the trailing
end) ABOVE the board. The chrome bar and the board (`[data-app-host-display]`) share
`max-width:420px; margin:0 auto`, so they align as one centred column. The 🎮 chip still drives
the pad by a held `Element` reference, so relocating it out of the pad's subtree changes nothing
functional — the e2e's attribute selectors (`[data-controls-toggle]`, `[data-host-reset/pause]`)
are unaffected. `onscreen::build` now returns the pad and chips as two separately-mountable
elements (`OnscreenControls`) rather than one combined wrapper.
**Owed upstream (workbench-go/arch):** the same chrome in the Avalonia frontend (the bridge
already emits every port, so the status port reaches it for free) — the browser half is the
consumer landed here.
**Foundation audit (`AUDIT-L5-COMPUTE-HOST-FOUNDATION-2026-08-01`) — the ratchet the debug-panel
v2 rework skipped, run retroactively.** The surface was found **largely sound** (arm,
heap, namespace, kernel-reuse all clean) with drift in **failure observability + i18n reach**: the
tick loop wasn't panic-resilient (→ **D22 candidate**, `guarded`); the s-expr renderer had zero
tests (→ extracted to native `program_host::sexpr`, 14 tests); the payload's failure/refusal prose
was hardcoded English and dropped the host locale (→ `t()` + `i18n::apply(boot_choice())`, and
`src/shell/app_host/` is now inside the i18n/UI gate globs so this can't recur silently); a
`MomentaryGuard` `Rc` self-cycle (→ `Weak` + `Drop`). **The one durable substrate fact:** the e2e
dist is a **dev/abort** build, so a REAL tick panic aborts the module there — the panic→`Err`
containment is gated by a **native** `guarded` test, the visible-fault **surface** by an e2e
query-param seam (`&app-host-fault-tick=N`); do not "upgrade" the e2e to a real panic.

**D23 — No unbounded network await on the boot path.** Between page load and the
frame loop running, every network operation carries an explicit deadline, and
exceeding it is a **state the boot proceeds from**, never a stall; a cached or
durable fallback that exists must be reachable within that deadline.

*Distinct from D13/D22*, which are about a loop that **panics**. This is a boot
that never **arrives** — and the observable is worse, because it is identical to
a hang with no marker at all: the frozen-frame watchdog installs *after*
`boot_load` returns (`main.rs`), so a boot that never returns never gets one.
No banner, no message, no exit.

*The recovery console counts, and it counts hardest.* **2026-08-27:** `tools/net-lint.sh`
originally scanned Rust and `assets/sw.js` only, leaving `index.html` — which carries the
service-worker registration *and* the L1 System Recovery BIOS — uncovered. That scope was
drawn around where the bug had been found rather than around where the rule applies. The
BIOS is the strictest case of D23, not an exception to it: it is what a user reaches
*because* something already hung, and an unbounded read there replaces a broken app with a
broken diagnostic, with no third tier beneath it. `index.html` is counted from that date, and
the behavioural half is `the_recovery_console_survives_a_blackholed_origin` — the panel must
reach a *reported* "could not reach the origin", never a spinner.

*Why it is not a rule about the word `fetch`.* **D23 bounds an await that is
blocking a defined alternative outcome.** A deadline is an improvement only when
there is something else to do on expiry — build-time defaults (D16), a cached
shell. Where the only outcomes are "the bytes" or "nothing" — a hashed asset
absent from the cache, where the URL *is* the version — a deadline converts a
slow first download of the ~30 MB bundle into a hard failure on exactly the
connections least able to afford it. Those sites stay unbounded **and say so**;
`tools/net-lint-baseline.txt` carries them by name rather than exempting their
files. Getting this boundary wrong in the enthusiastic direction is the likeliest
way to misapply this discipline.

*The distinction the whole thing turns on, because it is what made the symptom
disbelievable:* a network that **rejects** — interface down, DNS failure,
connection refused — rejects the promise promptly, every `.catch` and `.ok()?`
is reached, and boot continues. That case always worked, which is why the freeze
was intermittent. A network that **accepts and never answers** — captive portal,
half-open socket, a foreign LAN blackholing an address that used to work, an
overloaded CDN edge — never rejects anything at all.

*Source:* four same-shape instances. `assets/sw.js` `networkFirst` awaiting
`fetch` with no deadline while the cached shell sits unreachable in the `.catch`
(`grep -c setTimeout assets/sw.js` → **0**); `deployment_config::fetch()` on the
**cold** boot path, shipped and live on the build both production domains were
serving, plus R1's widening of it to warm boots
(`AUDIT-REKEY-RECONCILE-2026-08-27` F1); the worker `Ready` wait under build-key
skew (`REVIEW-2026-08-25` §3.3). Two languages, three subsystems, no shared code.
Prior art the omission is measured against: Workbox ships
`networkTimeoutSeconds: 3` on navigations by default, for this exact symptom
(AP28).

*Ratified on evidence, not on the count.* It was filed as a candidate precisely
because all instances were **code-read and none reproduced**, and it named its
own condition: *"ratify when G1 — an origin that accepts and never answers —
reproduces the blank page and the fix closes it."* That run now exists.
`tools/e2e/blackhole-serve.py` serves `dist/` and accepts-without-answering a
nominated path — the one thing `python3 -m http.server` cannot do, and the reason
this failure class had never been expressible in the harness. Observed **red on
the unfixed tree first**, with the failure being the stated mechanism: the
captured console stops dead at `app.rs:1740`, the line immediately before the
fetch, and never reaches `Frame loop started`. Both gates green after the fix.

*How / enforcement — all three, as owed:*
1. **`src/adapters/browser/net.rs`** — `net::fetch_text_bounded()`, the one bounded read. It
   covers **headers and body under a single deadline**: bounding only the header
   phase leaves the identical hazard one step later, since an origin may answer
   `200` and then never send a body. It therefore does not expose a `Response`.
2. **`tools/net-lint.sh`** (in `make lint`, baseline-ratcheted) — raw
   `fetch_with_str` / `fetch_with_request` outside the chokepoint, and bare
   `fetch(` in `sw.js` outside `fetchWithDeadline`. Verified by mutation: it
   fires and names the file.
3. **G1** — `boot_survives_a_blackholed_deployment_config` and
   `a_cached_shell_survives_a_blackholed_origin` in `tests/e2e_worker.rs`, both
   anti-vacuity guarded on the **server's own log** (the request must have
   arrived and been stalled), because a boot that never asked would otherwise
   satisfy every assertion for the wrong reason.

Neither static half subsumes the other: the gate proves a deadline is *honoured*
but only for the fetches that exist today on the paths it exercises; the lint
proves no *new* raw fetch has appeared but cannot tell whether a deadline is
respected.

*One deadline covers BOTH stall shapes, and that is measured rather than
derived.* There are two ways an origin can stall: send nothing at all, or send
complete headers and then no body. The second looked like a hazard the fix would
miss, because `fetch` is specified to resolve on **headers** — so a deadline
clearing its timer at that moment would be disarmed exactly when the body read
began, and the hang would move to `await cache.put('/', resp.clone())`. It does
not: `a_cached_shell_survives_an_origin_that_stalls_the_body` is green in ~5 s at
`NETWORK_DEADLINE_MS = 3000` and **red at 300000**, so the deadline is
demonstrably what saves it. That gate is kept although it found nothing to fix,
because the property is **engine behaviour rather than ours** and can therefore
change without any diff of ours touching it.

*What this does NOT close.* The `sw.js` deadline covers a **cached** shell. A
first-ever visit to a black-holing origin has nothing to fall back to, and no
deadline creates one — that remains E1 (reload retries), and it is the residual
the boot-slot work addresses, not this discipline.

**D24 — Any durable copy of someone else's bytes is a cache, and needs a
currency trigger. `if absent` is not one.** The durable entity tree is the single
source of truth *for state we own*. The moment a foreign artifact is written into
it under `/{me}/{foreign}/…` it is a **cache** of a remote mutable artifact, and
it needs a freshness model like every other cache layer here. A consumer may
guard on *"have I asked this session"*; it may not guard on *"do I already hold
a copy"*.

*Why this is a missing abstraction and not a reminder.* Every cache we designed
**as** a cache has a freshness model — `sw.js` is network-first for the mutable
shell, the browser HTTP cache gets `Freshness::Mutable` → `no-store`, the registry
has a TTL. The one that became a cache **by accident** has none, and it sits on
top of the ones that are correct: a presence check in the store short-circuits
all three, **because no request is issued at all**. `if cached.is_none() {
fetch() }` is the natural thing to write, it is correct for immutable content,
and nothing about the store signals that this path holds someone else's mutable
artifact. That is why it recurred per app, per site, per feature.

*We did not have to invent change detection; we were bypassing it.*
`fetch_entity_two_hop` already splits a **pointer** at a stable path
(`Freshness::Mutable`, `no-store`, 58 bytes, changes iff the entity changed) from
a **body** addressed by its hash. The pointer *is* the version and the answer is
exact — not a TTL, not a heuristic. And the local half of the comparison is
already in the tree: an `Entity` carries its canonical `content_hash`, the same
`Hash::compute(type, data)` the pointer holds. **The pin was never missing.**
`CacheProvenance::pinned_root_hash` — added to hand-roll this answer at a second
layer, and read by nothing that decides — is therefore not merely unwired, it is
a duplicate of a fact the substrate already stores. Two correct implementations
of change detection and a consumer layer that called neither.

*Source:* four incidents in two shapes, which is what promoted **AP30** from
anti-pattern to discipline. The **record** shape (`peer_supersession`, 2026-08-27:
a durable record of a remote assertion with no way to re-ask) and the **cache**
shape (2026-08-28, found on live production by devops): the **app bundle**, fetched
only when absent, so every returning profile ran the app code it first downloaded,
**silently** — `boot_load: complete`, frame loop armed, every fetch `ok`,
week-old app on screen; `precache_origin_sites` **skipping every manifest it
already held** while its own sibling `warm_peer_sites` refetched unconditionally;
and the already-fixed **catalog**, whose repair landed on the file carrying
metadata and not the file carrying the app, in a diff that stared at both.

*Two corollaries, both of which are where the naive version goes wrong.*
**(a) Absence of evidence is never evidence** — an unreachable origin, an
unparseable answer or an expired D23 deadline must leave the held copy
**untouched**. A cache that drops what it cannot re-verify converts a brief
outage into a missing app, which is strictly worse than the staleness being
fixed. **(b) Unchanged must be free of side effects** — no durable write, no
dirty flip. A "refresh" that rewrites an identical record every boot is
accumulation (D9), and on this surface it would replace a running app's
`<iframe>` and restart it.

*How / enforcement — both halves, as owed:*
1. **`src/domain/content_site/foreign_cache.rs`** — `ensure_current`, the one entry
   point, owning presence **and** currency. `Currency` is
   `Fetched | Unchanged | Unavailable` and deliberately **has no variant meaning
   "I already had one, so I did not look."** `HeldHash` can only be produced by
   `held_hash`/`held_set`, so a consumer cannot hand it a judgement of its own.
2. **`tools/foreign-cache-lint.sh`** (in `make lint`, baseline-ratcheted) —
   direct calls to the per-artifact fetchers outside the entry point. It lints
   the **module boundary**, not the defect's shape: the audit's proposed rule
   (a durable read of a foreign path used as a fetch guard) is the true one and
   an unreliable grep, and **AP29** is the entry for a gate that counts prose.
   Verified by mutation — it fires and names the file.
3. **`an_app_republished_under_a_stable_identity_reaches_a_returning_profile`**
   (`tests/e2e_worker.rs`) — publish, boot, **republish under the same
   identity**, boot the same profile again, assert the new bytes are in the
   player's `srcdoc`. It asserts the rendered marker, never that a fetch
   happened (AP31), and its negative half asserts the **old** marker is gone.

*Ratified on the gate, not on the count.* AP30 named its own condition — *"a
discipline with no enforcement point does not count; ratify D24 in the same change
that lands the gate"* — because none existed for the cache shape. **No gate
anywhere in this repo had ever visited an origin twice across a publish**, which
is exactly why devops found this in minutes on a real deploy and a green suite
never could. The gate now exists, was observed **red on the unfixed tree** with
the failure being the stated mechanism (the returning profile still rendering
`APP-MARKER-V1`), and green after the fix. Its fixture also reproduces the
production shape offline for the first time: across two publishes the catalog is
**byte-identical** (`146bfc3d…` → `146bfc3d…`) and only the bundle pointer moves
(`cfbfc227…` → `e48d98cb…`) — which is devops' edge measurement (139/139 objects
byte-identical, `active_version` unmoved) in a test.

*What this does NOT close.* The lint cannot catch a consumer that calls
`ensure_current` *conditionally* on holding a copy — the boundary stops the
fetch from being reachable, not the call from being guarded. That is what the
gate is for, and it covers one artifact (an app bundle) on one arm (Direct-IDB).
The **Worker arm** has executed none of it: there, the sync read answers from a
per-subscription mirror that fills asynchronously, so a Worker run can miss its
own cache, refetch, and go green for a reason unrelated to the fix. A Worker run
is a second, separately-labelled assertion — never the one quoted as proof.

**D25 — A value that can be refreshed from a remote source carries WHO SET IT.
A heuristic on the value is not provenance.** Any field a deployment, registry or
peer may declare, and that the local profile may also let the end user set, holds
a mark saying which of them wrote the copy we hold. The refresh path branches on
**the mark**, never on what the value happens to look like.

*Why a value test can never answer this.* `MODEL-STAKEHOLDERS-AND-OWNERSHIP` §2.2
states the premise outright: **a value a deployment seeded and a value the end
user deliberately chose are byte-identical in the entity.** There is no residue
to inspect. So every value test is a guess about intent dressed as a fact, and it
fails in whichever direction its author did not picture — `home_is_local` read
*"the user set this"* as *"the user set this to something **local**"*, and the
whole remote half of the choice space fell through a guard that had been reasoned
out correctly in its own comment thirty lines above.

*Why it is a discipline and not a reminder.* The mechanism was already built,
twice, for the same question one field over — site origins carry
`source: deployment | user` with `Adoption::KeptUserOverride`, and the registry
pin resolves to `(RegistryPin, PinSource)`. **Four answers to one question in one
codebase, and the two fields that answered it with nothing are the two that had
defects.** That is precisely the failure the stakeholder model was written to
stop; its own opening records four design threads each drawing this line
differently before anyone wrote it down. A rule that says *put a mark on it* is
therefore not new machinery, it is the standing instruction to stop inventing a
fifth answer.

*Source: two incidents, in different subsystems, with different consequences —
which is what cleared the ladder.* **(a)** Site origins, B1: `put_if_absent`
standing in for *"the user overrode this"*, where the cost was a silently ignored
override. **(b)** `home_site`, 2026-09-02: `home_is_local` standing in for *"the
user set this"*, where the cost was **larger than the field** — a user who picked
a cached foreign site as their startup page had it overwritten on the next boot
*and* got a **durable supersession record naming their own choice as a retired
publisher**, after which `resolve()` rewrote every stored reference to it. No
re-key was required to reach it: the adoption branch is `new_peer != stale_peer`,
true the moment the user's choice differs from the domain's declaration.
Reproduced red through the real Settings picker before any fix, with both halves
in the log.

*The corollary that decides the shape of the fix.* **Unmarked must read as the
party who cannot be asked** — here, `Deployment`, for B1's stated reason. The cost
is real and is stated rather than hidden: a user who chose a remote home under an
older build is not protected until they choose again. The alternative — treating
unmarked as *user* — would freeze every profile that ever contacted a deployment
against the routing repair that incident A's fix exists to deliver.

*And the scope corollary, because this is where the rule gets over-applied.*
**One field, one mark.** The model says so itself: the tree-wide ownership
partition (R6) is *"not a prerequisite… treating it as one over-scopes that
work."* D25 obliges a mark on the field being refreshed, not a partition of the
tree.

*How / enforcement — both halves, as owed:*
1. **`session_config::decide_home`** — the single, **pure** expression of the
   precedence, returning **five** outcomes rather than a bool (*kept it, the user
   chose it* / *kept it, it is local* / *adopted the declaration* / *nothing to
   do* are different facts, AP40). Being pure and native, every combination of
   provenance × declaration is gated by `make test` on both arms instead of only
   through Selenium — and Doctor's check 1 **consumes** it rather than
   re-deriving it, which is how the first version came to tell a user their
   deliberate local home was a stale routing fact.
2. **`every_deployment_declared_field_says_who_owns_it`** (`deployment_config.rs`)
   — a **census**: one row per field the document may declare, each classified as
   deployer-only / user-may-override-by-*named mechanism* / adopted-only-on-first
   -contact, **with the count asserted**. Adding a field to
   `/entity-deployment.json` fails the build until someone answers *whose value
   wins on the next boot*, and a row claiming a mechanism must name it — a claim
   with nothing behind it is the defect the census exists to catch.
3. Behavioural, both directions:
   `a_home_the_user_chose_is_not_overwritten_by_the_deployments_declaration`
   (browser, through the real Settings picker) and
   `a_user_chosen_home_is_kept_and_a_deployment_seeded_one_is_adopted` (native,
   **one bit apart**, so incident A's repair cannot be lost to this fix).
   Falsified on the writer half and the reader half independently.

*Ratified 2026-09-02, on the operator's call, with the caveat recorded rather
than dropped:* the second instance was found and fixed by the same session that
wrote the rule, which is exactly when a rule is most likely to be
over-generalised. It is ratified now because the evidence is in one place and
both enforcement points exist; **it is reviewed against a third instance found by
someone else, and removed if unearned within a release cycle** — which is the
ladder's own term for a discipline promoted early, and is why the scope corollary
above is part of the rule and not a footnote to it.

*What this does NOT close.* It marks one field. Nothing forces a *new*
refreshable field to carry a mark except the census — and the census only sees
fields the **deployment document** declares, so a value adopted from a registry
or a peer is outside its reach. It also says nothing about **when** a divergence
should be reported rather than obeyed; that is check 1's job, and check 1 has no
browser gate.

*The early-promotion review, run 2026-09-02 by a later session (the rule's own
term, discharged).* Swept the gap the paragraph above names — values adopted from
a registry or a peer, which the census cannot see. **Verdict: the shape recurs;
no third defect.** D25 stays.
- **Checked and already marked:** site origins (`source: deployment | user`),
  the registry pin (`pinned_registry() -> (RegistryPin, PinSource)`), `home_site`
  (fixed). **Checked and not applicable:** `RosterEntry::label` is user-set with
  no remote writer, so there is nothing to be refreshed *from*.
- **The census is complete at the top level** — nine rows against nine
  document-declared fields, count asserted; `enabled`/`show_toggle`/`locked` are
  nested under `site_mode`, which is classified as a whole.
- **The third instance of the SHAPE, and why it is not a third incident:**
  `connectors::plan_self_adoption` keeps a user-edited connector label across a
  backend repoint by testing `!prev_label.trim().is_empty()` — **a value
  heuristic standing in for *"the user set this"***, which is precisely D25's
  premise. It is worth recording because the function's own doc opens *"A label
  is the user's; an address is the backend's"*: the author had the ownership
  question explicitly in hand and still answered it with a guess. But it fails
  only in the direction its author chose deliberately and documented in a test
  (*"a blank stored label is not an edit"*), and the cost is a cosmetic revert to
  the default name, self-correcting on the next edit. So: **evidence the rule
  generalises, not evidence of a third harm.**
- **Standing limit, unchanged:** this review was a targeted sweep of adoption
  paths, not an exhaustive audit of every durable write.

**D26 — A rig may not hand the product a premise that has expired. A fixture
that pins a clock pins its validity window too, and writes the expiry where a
person will see it.** Any test input carrying a lifetime — a registry binding, a
signed root with a TTL, a token, a dated corpus — is emitted so that it is
**live by construction at the moment the gate runs**, or it is pinned *with* a
TTL long enough to outlive its use **and** a documented expiry date. The default
is to issue at the real clock; pinning is the exception and needs the second
half.

*Why it is a discipline and not a note in a fixture.* Because the failure does
not present as a broken fixture. **It presents as a product defect, with a
plausible story already attached** — see `AP60`. The product does exactly the
right thing (refuses a lapsed credential), every layer below is correct, and the
red surfaces several steps downstream in whatever gate consumed the artifact. A
lapsed premise is indistinguishable, from inside the gate, from the defect the
gate was written to catch; the rig is the one place that can know, and it only
knows at emit time.

*Source: two instances, in different subsystems, and the first one's fix did not
reach the second — which is what cleared the ladder.* **(a)** The cross-impl
**vectors corpus** (`tests/fixtures/registry-federation`), pinned at
`1756000000000` = 2025-08-24 and therefore expired 2025-09-23 at the 30-day
operational default, **found over a year later** and from outside this repo, as
`entity-workbench-go`'s `B-15`. The corpus had pinned its *bytes* and said so;
**a committed corpus pins bytes, not freshness**, and its README recorded only
the cut date. **(b)** The **registry-walk e2e rig**
(`emit_registry_walk_fixture`), pinned at `1789000000000` = 2026-09-10 and
expired **2026-10-10**, found one day later as `B-28` — and attributed, for a
session, to a `seq` floor and a 58-commit kernel bump. Instance (b) was authored
2026-09-22, *after* (a) was understood, by a session with no reason to read the
Makefile block that carries the lesson. **Nothing swept the fixtures when (a)
was fixed, because (a)'s fix was a comment.**

*The corollary that decides the shape of the fix.* **Byte-reproducibility and
freshness are different requirements, and only one of them is usually needed.**
Ask what the pin buys: a corpus that is *diffed* against a fresh emit needs the
pinned clock and pays for it with an explicit long TTL plus a written date; a
fixture **re-cut on every run and consumed in the same run** — which is what
nearly every e2e rig here is — gets nothing from the pin and should issue at the
real clock. `B-28`'s rig pinned the clock for reproducibility it never used.

*How / enforcement — three points, all in place rather than promised:*
1. **`emit_registry_walk_fixture` asserts its own binding is live** before the
   fixture is handed to a browser, and the message names `B-28` and the choice
   that re-introduces it. **Falsified 2026-10-14:** re-pinning the clock reds at
   the fixture in 6.9 s with its own reason instead of 32 s in a gate about a
   publication probe.
2. **The gate asserts the premise it depends on, not merely the click that set
   it up** — `a_name_resolved_from_a_registry_opens_a_publisher_that_reads`
   requires `phases.resolve == "done"` before grading the probe, and says in the
   failure text that `binding expired at …` here is the rig and not the product.
   Falsified independently by neutering point 1.
3. **The vectors corpus carries its TTL and its expiry date in both the Makefile
   block and the corpus README** (`FED_VECTORS_TTL_DAYS := 365`, live until
   2027-10-02), from instance (a)'s fix.

*What this does NOT close, stated rather than implied.* **Point 3 is still
prose, and prose does not fire.** The corpus lapses on 2027-10-02 and nothing
would announce it; point 1 covers exactly one fixture. `B-32` carries the two
checks that would close it — a freshness test on the committed corpus, and a
lint for `--issued-at=<literal>` in a fixture emitter — and until one of them
exists this discipline is enforced by one assertion and two documents.

*Candidate per-diff question:* **does this change give a test an input with a
lifetime — and will that input still be valid a year from now, or does something
say when it stops?**

*Ratified 2026-10-14 on the ladder's ordinary terms* — two instances, different
subsystems, different discovery paths, with the second found while closing a row
that had mis-attributed it. The usual early-promotion caveat does **not** apply:
instance (a) was found by another seat a year before, so this is not a rule
written by the session that found its only example.

**D27 — A synchronous read of shared state is a read of a SUBSCRIPTION, and
coverage belongs to the live subscription set, not to the surface doing the
reading.** On the Worker arm — the durable-storage arm — `Peers::get_entity` and
`Peers::tree_listing` do not read a tree. They read the **per-prefix cache
mirror**, which holds only prefixes some `watch_prefix` has primed. An uncovered
read therefore returns the operation's empty value *successfully*: `None`, `[]`,
`0`. There is no error, no warning in a default build, and no difference
whatsoever between *"nobody has one"* and *"I did not look."*

*Source:* `[[feedback_worker_cache_get_needs_subscription]]`, and then seven more
instances across three subsystems and five registries — `list_child_pages`, the
site-mode toggle, the `settings/ui` preference entity (B-47), the connections
registry read by **two** windows at once (Chat's start-a-chat picker and the Apps
window's Saves *send to* picker), the connections registry again in the Shell's
`PeersBinding::connected_peers`, and the authz + peers registries in the Access
Log (all 2026-10-29).

*Why it is a discipline and not a gotcha:* every single instance shipped looking
like working code, and **most of them did work** — because some *other* surface
happened to subscribe the same prefix. That is the whole shape. Three ways a
read can be covered, and only two are sound:

* **By the reading surface itself.** Sound, and it buys a second thing: a change
  to the registry repaints that surface.
* **By a standing, app-lifetime subscriber** (`SiteOverlay::new` for site
  origins, `ConnectorRegistry::new` for connectors, `App::app_settings_watch`
  for `settings/ui`). Sound **for reading** — it primes the mirror for
  everybody. It marks no window dirty, so a reader relying on it renders
  correctly and will **not** re-render on a change; where that bound exists, the
  reader states it.
* ⛔ **By another window that happens to be open.** *This is the defect*, and it
  is indistinguishable from working until somebody opens a different set of
  windows. "Whether Chat worked depended on which other window you had open" is
  not a symptom description — it is the definition.

*And the converse, which is what keeps the rule usable:* **an uncovered read is
not automatically a defect.** A measured Worker boot emits several, and the
benign ones are benign by construction — compensated by an awaited authoritative
`get_entity_async` (every window in AP41's `Care::Hydrates` class does exactly
this, on purpose), or by a write that seeds the mirror on the same path in the
same session. **The defect is an uncovered read with no compensating
authoritative read.** A rule that flagged all of them would be ignored inside a
week, which is worse than no rule.

*How:* subscribe what you read, **on the peer the reader resolves against** — the
app-tier registries live on the *system* peer whichever peer a window is bound
to, and getting that wrong looks exactly like getting it right. If a standing
subscriber covers it instead, say so at the reader and state the re-render bound.

*Enforcement — three points, and the division of labour between them is the
load-bearing part:*
1. **`tests/worker_read_coverage_census.rs`** — the standing gate. Walks
   `src/shell/views/` at test time and requires every reader of a declared registry to
   be covered by itself or by a named standing subscriber. A `Standing` row
   asserts the file it vouches for still holds the subscription.
2. **`tests/window_hydration_census.rs`** — the *compensated* category's gate. A
   surface that caches a construction read must override `hydrate_durable` or
   genuinely re-read, and the table asserts its own length.
3. **The `audit-worker-reads` cargo feature** (`peers_worker::warn_if_unsubscribed`)
   — an **opt-in hunting tool**, for the session where you are chasing a "renders
   empty on Worker, fine on Direct" bug. ⛔ **Deliberately NOT a gate**, decided
   2026-10-29 under B-48 and for two measured reasons: (a) its warning count is a
   function of which windows a run opened, not of the code — the benign
   construction reads of AP41's class went from eight windows to eleven in one
   session — so a ratcheted baseline over it is a flaky gate wearing a ratchet's
   clothes; and (b) **it warns only about reads that actually run.** The
   2026-10-29 runtime sweep, driven across all 28 spawnable window types, found
   the Chat instance and **missed the Apps one**, which sits behind the Saves
   panel. *A source check reaches code a browser did not walk, which is exactly
   the half a runtime instrument cannot cover.*

*Per-diff question:* **does this change read shared state synchronously — and is
the prefix it reads subscribed by THIS surface, or by something whose lifetime I
can name?** "It works when I try it" is not an answer to this question; it is the
symptom.

*Ratified 2026-10-29, far past the ladder's bar* — eight instances, five
registries, three subsystems, found by four different methods (a user report, a
runtime lamp, a source census, and fixing another gate's roster). No
early-promotion caveat applies; the only thing worth noting is that it took this
long to be written down as a rule because each instance was filed as its own bug.

**D27 amendment (2026-11-20) — *and nothing is written on an answer the reader
could not establish.*** The rule above is about *showing* a value; its second half
is about *acting* on one. **A synchronous read answers here, loading, unreadable or
not held, and only "not held" — established — is absence.** A write derived from a
read builds on *here* or *established absent*, and on anything else writes nothing
and says so. Arch's wording, which binds the same thing across implementations
(store proposal DRAFT 2 §6.7.6 item 3): *an actor that cannot establish a fact does
not act on either answer.*
*Three shapes, three discovery paths:* (1) the Worker mirror's uncovered read, the
eight instances above; (2) **AP96** — the Direct arm's cold body after core step 5
(e), 24 writers live at once, found by an audit review (`B-161`); (3) `B-175` —
*absent* vs *unreadable* in `WarmClosures`, found by `B-72`'s design. And a fourth,
**`B-177`**: the Worker mirror answered `read_for_write` with *Absent* for a path
whose subscription had not seeded, or that nothing subscribed. That is shape (1)
reaching the write path, closed 2026-11-20 (b): `MirrorRead` keeps the five answers
apart.
*How:* `Peers::read_for_write` (`Here` / `Absent` / `NotYet`), never
`get_entity(..).unwrap_or_default()` before a write; `has_entity` /
`entity_header` for existence and size; a seed through `put_if_absent`.
*Enforcement:* `tools/write-over-read-lint.py` (`make lint`, baseline-ratcheted: a
new `get_entity` → default → write chain fails); the `read_for_write` rows in
`make test`; core's `core/store/tests/error_as_absent_sites.rs` and
`core/peer/tests/a_failed_read_is_not_absence.rs` for the store-level half.
*Enforcement, the Worker arm:* `peers::mirror_read_tests` (native, over the
classifier the arm calls). ⚠ **No browser row writes before a snapshot lands**: the
suite measures that the stricter answer broke nothing, not that the race is closed.
*Per-diff question:* **does this write build on a read — and could that read have
answered "not yet"?**

---

## 4. The review questions (run on every diff)

The disciplines' enforcement surface — short enough to run every change. Six
inherited, three substrate-native.

1. **Which layer is this?** L5 / L4 / L3 / L2.5-kernel / browser-OS / host-OS.
   If the layer isn't obvious, the code is confused about its place.
2. **What kernel service does this consume / reimplement?** If we reimplement,
   name it and justify (D1).
3. **What's the capability surface?** Privileged op gated, held-cap set
   explicit, fails closed (D3).
4. **Failure mode if the kernel misbehaves AND if this code misbehaves?**
   Symmetric (D7).
5. **What's the accounting?** Every `Closure`/listener/`Rc`/cache add → drop
   path identified at the same change; every persisted entity → writer /
   reader-at-boot / GC story; every per-peer cache → eviction at close
   (D9, D12).
5b. **What did this change make redundant, and did I delete it?** If it
   introduced an authoritative source for a fact something else already stored,
   the mirror goes in the same arc — or the remaining read is a dated,
   written-nowhere migration fallback with its removal condition recorded
   (D9, AP17). "We demote it later" is the tell; there is no later.
6. **Does the test cross the real loops?** Cross-reload, real-store, the right
   **mode** (Direct *and* Worker), the right **runtime** (WebKitGTK too) (D10).
7. **Which arm?** Is any Direct-only API reached without guarding via the
   bound peer's `peer_context`? (D15)
8. **Can this panic in a frame?** If so, does it kill the rAF loop? (D13)
9. **What persists, where, with what fallback and cold-return story?** (D16)
10. ⭐ **(candidate, 2026-11-10) NAME THE OPERATION.** For any product verb —
    *share*, *keep current*, *offer*, *open with*, *publish* — say which
    **handler**, which **resource** and which **grant entry** it is. If that
    sentence cannot be written, the code is either inventing a mechanism the
    substrate already ships, or inventing one it should not have. **And in a
    report: never write *we have no X* where X is a composition — write which
    call is missing.** Earned by `REVIEW-2026-11-10-d`: a handoff said *"there
    is no sync"* about `revision:pull`, which ships in the kernel with four of
    its five param builders in the SDK; the real gap was **one grant entry, one
    config call and one param builder**. Question 2 asks what we *reimplement*;
    this asks the cheaper question first — *what does this verb already ARE*.
    ⚠ Held at candidate: one instance. A second in a different shape promotes
    it, and the natural second is a surface that cannot name its grant.

> Started as Godot's six; grew to nine when the substrate disciplines were
> promoted. The list IS the disciplines.

---

## 5. Anti-pattern catalog

Each entry: name · the real incident that earned it · the discipline that
owns it. **The bug is what makes the rule non-negotiable** — every one of
these shipped in this repo.

- **AP1 — `Closure::forget()` permanent leak.** Forgets a JS function-table
  slot forever. [D12] *Incident: the standing AGENTS.md prohibition; `DomCtx`
  exists to make it unnecessary.*
- **AP2 — Defaults-to-primary peer-scoping.** A cross-peer wire surface
  silently using `primary_peer_id`. The `Subscribe` leak broke
  every non-primary peer in worker mode *for months* because tests only
  covered primary; the §4.3 query/count/execute hard-code is the reachable
  residual. [D2, D15, `[[feedback_audit_peer_scoping]]`]
- **AP3 — A single frame panic freezes the whole app.** Content Site panicked
  in `frame()`; the rAF loop died; every downstream e2e failure was collateral
  and the diagnosis took hours. [D13, `[[feedback_frozen_app_is_a_frame_panic]]`]
- **AP4 — Arm-split: a Direct-only API on the Worker arm.** `ensure_demo_site`
  called `peer_context_or_default().store().put()` (then `peers.rs:392`, a
  `panic!` on the worker-backed primary). *The offending method has been
  deleted — the incident is closed at the type level, but the rule stands
  for the remaining Direct-only APIs (`sdk()`/`peer_shared`/sync `delete_peer`).*
  [D15, `[[project_peer_sdk_arm_model]]`]
- **AP5 — Add without paired remove.** A `subscribe`/connection/`add_child`
  without its teardown identified at the *same* change. WindowWatch-drops-on-
  close is the right shape; a missing `unregister_peer` on delete is the wrong
  one. [D9]
- **AP6 — Borrowed framing.** Plan/handoff text propagated across sessions as
  fluent prose never re-grounded against code. The ":2918 substrate broke
  connect" misdiagnosis was this; so was the stale §6.A rAF description we just
  caught (the `try_borrow_mut` guard already exists). Fluency ≠ verified.
  [D8, `[[feedback_borrowed_framing]]`]
- **AP7 — Green-suite blindness.** 331 native + Worker-e2e green while the
  Direct-arm app froze. [D10, `[[feedback_verify_user_facing_surfaces]]`]
- **AP8 — Tree not durable outside Worker mode (was mis-framed as
  "offline-wipe").** ✅ *Resolved by F1/F2: Direct and Tauri run a durable
  main-thread IndexedDB store and Direct is the default; both arms share one
  store core that commits a write before it answers (MODEL §3, invariant 16).
  The entry is kept as the record of the class.* As written: Worker mode
  IS durable (OPFS flush-on-write); **Direct (the auto-fallback) and Tauri keep
  the tree in-memory and lose it on every reload** — the real north-star
  violation. The "offline hard-refresh wipes state" is partly a mislabel: for
  Direct/Tauri nothing was durable to wipe; for Worker the OPFS tree survives
  and the only offline risk is the asset server being unreachable so the app
  can't re-boot. Real fixes: durable Direct/Tauri (F1/F2) + offline-tolerant
  asset loading (F3). [D16, `[[project_persistence_offline_wipe_bug]]`]
- **AP9 — Defined-but-uncalled cleanup primitive.** An eviction/`unregister`
  hook that exists but no production teardown path calls — a "half-discipline."
  [D9] *Forcing function: every eviction primitive's production call sites are
  reviewed at PR time; zero callers = a violation or a tracked deferral.*
- **AP10 — Latent infrastructure rots.** Infra added for a use case without a
  test exercising it in the same commit (the "unused param for months" class).
  [D5, D10]
- **AP11 — Defensive code that lies.** Unconditional error-log on a failure you
  have a fallback for — masks real errors. Decode-fallbacks are handled, not
  error-level. [D8]
- **AP12 — Mirror-first architecture: reinventing an unbuilt kernel extension
  with app-tier mirrors.** `connections` + `connection_health` substituted
  hand-rolled, event-sourced mirrors for the *spec'd-but-unbuilt* connection
  owner (`EXTENSION-NETWORK` / `system/peer/status`) instead of consuming the
  kernel model or routing the gap upstream — so the app must later *unwind* the
  mirrors rather than converge. The tell: a subsystem grows across sessions while
  every diff passes the nine questions locally, because per-diff review never
  asks "does a core extension already own this?" [D1, D8,
  `AUDIT-CONNECT-PEER-FILETRANSFER-2026-07-14 §8b-§8d`]
- **AP13 — Compensate a stale mirror with a second mirror.** A derived copy
  drifts (the add-only `connections` registry, stale-forever), so a *second*
  derived copy (`connection_health`) is added and read "instead" — both drift the
  same direction; now two lie. The fix for a drifting projection is to reconcile
  to the source, never to add another projection. [D9]
- **AP14 — Auto-heal keyed to the wrong error class.** `execute_reauth` retries
  only on `Ok(status==403)`; the real failure is a transport `Err` ("closed
  connection"), so the recovery path compiles, tests green on the class it
  handles, and **silently never fires** on the class that actually happens.
  Recovery must key on the failure that occurs, proven by trace. [D7, D13]
- **AP15 — Arm-split: a capability installed on only one arm.** The second
  instance of AP4's family, one level up. The §6.5 WebRTC establisher was wired
  into the Worker arm only — not from a platform constraint (`with_live_establish`
  is arm-neutral and already present on Direct; `RTCPeerConnection` is main-thread
  on *both* arms) but because the Worker path was built first for S5. Result: a
  whole capability unreachable in the **shipped Direct/IDB** deployment, invisible
  because native + Worker-e2e were green (AP7). The tell: an arm-neutral seam that
  is *present* on both arms but *called* on only one. Fix: install on the shipped
  arm first; the A-series moved it to Direct and proved it (`make e2e-webrtc-chat`
  default mode). [D15, `[[project_peer_sdk_arm_model]]`,
  `HANDOFF-2026-08-06-direct-arm-webrtc-PROVEN`]
- **AP16 — Demoting a "hack" without testing the shipped arm with it off.** The
  chat delivery poll was assumed a worker-era crutch, to be demoted once the
  Direct arm had subscribe + WebRTC. Demoting it to a slow reconcile **regressed
  delivery asymmetrically** (B→A reactive-OK, A→B missed) — the fast poll was
  silently *retrying §6.5 establishment* (hundreds of offer deposits, not one) and
  *covering the direction subscribe misses over WebRTC*. A "redundant" mechanism
  is only redundant once the thing it silently backstops is proven to stand alone.
  Test the shipped arm with the mechanism removed **before** calling it a hack.
  [D10, D13, `HANDOFF-2026-08-06-direct-arm-webrtc-PROVEN`]
- **AP17 — Half-converged migration: introduce the authoritative source, keep the
  mirror.** The correct fix for AP12/AP13 is to consume the kernel model — but
  landing the kernel source *without retiring the app-tier copy in the same arc*
  leaves **more** duplication than before, not less, and with no rule about which
  copy wins. *Incident (2026-08-11 → 08-13):* publishing `system/peer/transport`
  routes closed the "app is the address book" inversion, and `connections.addr`
  stayed. For two days a remote peer's address lived in **three** durable places
  (`connections.addr`, `system/connection.address`, the route) across **two key
  spaces** (Base58 vs identity-hash hex), while the retirement sat on a
  "remainder" list and was deprioritized twice — each time for a defensible
  local reason. The tell is the phrase itself: *"and later we demote X"*. There
  is no later; the mirror is load-bearing until something stops reading it.
  **Rule: the arc that introduces an authoritative source is not done until the
  mirror's last reader is gone or the remaining read is a dated, written-nowhere
  migration fallback.** A read-only compatibility shim is acceptable *only* with
  its removal condition recorded at the same change (D16 cold-return is the
  usual reason one is needed). Its own forcing question, now question 5b below:
  **"what did this change make redundant, and did I delete it?"**
  [D1, D9, `MODEL-REMOTE-PEER-FACTS` §2]
- **AP18 — A render input with no dirty signal of its own.** The render reads an
  in-memory structure — a `thread_local!`/`static` registry, a derived cache —
  that can change *without* dirtying the surfaces that read it, so its
  invalidation is borrowed from some *other* subscriber's watch. Whenever the
  render wins that race the correction is never painted, and because the borrowed
  signal was consumed, **nothing ever repaints it**. The surface is permanently
  wrong, which reads as "flaky" but no amount of re-polling touches it.
  *Incident (2026-08-13):* the Settings theme dropdown is a pure read of
  `theme_tokens::USER_THEMES`; `register_user_theme` / `unregister_user_theme`
  mutate it while touching no `DirtyFlag`; `frame()` reconciled the registry
  *after* `dom.render`. A theme deleted from the tree stayed in the dropdown
  forever — 15s of polling with forced layout flushes changed nothing, which is
  the signature. **Rule: anything the render reads must be invalidatable.** Give
  the structure its own `DirtyFlag`, or reconcile it before the render and treat
  that order as load-bearing (and say so at the call site). Note the diagnostic
  trap this creates: `peer_registry.sync` sits under the *same* line order and is
  **fine**, because it writes to the tree and tree writes dirty their watchers —
  so **check the mechanism, not the position in the frame.**
  **Corollary (2026-10-25 → 10-26, two instances in the windowing arc): a
  SIGNATURE is an invalidation mechanism, and it must enumerate every input the
  thing it gates renders from.** A signature-gated rebuild is the
  dirty-flag pattern with the flag computed from a string, and it fails the same
  way — silently, permanently, and as "it just doesn't update". *Instance 1
  (shipped, found by the operator in a minute):* desktop mode's start button
  flipped `shell_open`, which the **palette's** signature does not include, so a
  signature-gated palette never re-classed and the menu never appeared.
  *Instance 2 (caught before shipping, only because the first was fresh):* the
  **taskbar's** signature carried neither the windowing mode nor the tile preset,
  so desktop→tiled left the arrangement button off the bar and pressing it never
  changed its own label. The tell is identical to AP18's: a control that is drawn
  and correct about every input it was told about. **Grep every `last_*_signature`
  when you add an input to what it gates.**
  [D4, D13, `AUDIT-THEME-DELETE-STALE-DROPDOWN-2026-08-13` §8 F1,
  `HANDOFF-2026-10-25-b` §2 defect 3]
- **AP19 — The optimistic update as test crutch.** A handler mutates local state
  *and* dispatches the durable write, and the test cannot tell which one
  satisfied it — so the test passes on the optimistic path while the reconcile
  path underneath is broken, and reports green over it.
  *Incident (2026-08-13):* e2e Phase 26.8 exercised delete-a-theme for a session
  while the projection was broken, because `delete_theme` unregisters
  synchronously *before* dispatching the remove; the reconcile it nominally
  tested was a no-op (`removed=[]` in the trace). **Rule: drive the change from
  the far side** — make it happen where only the reconcile can carry it (Phase
  26.9 deletes straight from the tree via the Shell's `rm`) — **and verify the
  gate red before the fix.** A gate never seen red is not a gate.
  [D10, `AUDIT-THEME-DELETE-STALE-DROPDOWN-2026-08-13` §10]
- **AP20 — Invalidation narrower than the read.** A cache is *read* across one
  scope and *invalidated* across a smaller one. Every read sees the whole shared
  surface; each change wakes only the one participant it was addressed to. A
  reader whose own event arrives before the others' observes a half-updated
  shared state and is never woken again — the events that finish the update
  belong to somebody else. Permanently stale, and **which** reader loses is
  decided by delivery order, so it presents as flake and is immune to polling.
  *Incident (2026-08-13):* `WorkerProxy::cache_get`/`cache_list` answer from the
  **union of every subscription's mirror**, while each `Change` poked only the
  addressed `sub_id`'s `notify_tx`. Four subscriptions held the themes prefix; a
  delete arrived as four events; the reader owning the second reconciled against
  a union the other two hadn't cleaned, and never reconciled again. **Rule: any
  shared read surface must be invalidated across the same scope it is read
  across.** The tell is a per-item/per-subscriber notification sitting next to an
  aggregate read — if you merge N sources on read, you must wake all N on write.
  [D4, D14, `AUDIT-THEME-DELETE-STALE-DROPDOWN-2026-08-13` §8 F3]
- **AP21 — Detecting change by diffing around your own pump.** A frame-pumped
  component reports "did anything change?" by snapshotting its state before and
  after calling its own `pump`. But a pump's job is to *start* asynchronous work;
  the results land **between** frames. So the two snapshots are equal precisely
  when something did change a moment earlier, the caller reports no change,
  nothing repaints, and the surface freezes on a stale state forever. The tell is
  a comparison whose two sides are taken microseconds apart around a call that
  spawns.
  *Incident (2026-08-13):* `PeerConnectionsModel::pump_meet` diffed
  `MeetSession::status()` around `session.pump()`. A meet whose dial had already
  **failed** kept rendering "Searching…" indefinitely — in a section written
  specifically to never leave a search unresolved. **Rule: the component owns a
  change flag set at every mutation site — including inside its spawned landings
  — and the surface consumes it (`take_changed`).** This is AP18 in a component
  that has no tree write to ride: same rule ("anything the render reads must be
  invalidatable"), different carrier. And note what it cost to find: three native
  tests and a native poll-until-true loop all passed over it, because a loop that
  re-reads until it sees the change cannot notice that nobody was *told*.
  [D4, D13, `STATUS-2026-08-13-naming-modes-meet-at-a-name`]

- **AP22 — A capability whose decision has no surface.** A feature is split into
  a *capability* (may we?) and a *decision* (do we?), which is right — until the
  capability becomes user-reachable and the decision does not. Then every build a
  user actually runs satisfies half the condition and silently does nothing. It
  passes every gate, because the harness sets the decision by URL or build knob,
  which is exactly what a user cannot do. The tell: a decision knob readable only
  from `option_env!` or a query param, guarding a capability that a *UI surface*
  can now supply.
  *Incident (2026-08-13/14):* the §6.5 establisher needed `ENTITY_WEBRTC_ENABLE_
  PRIMARY=1` **as well as** a signaling node. When the connector registry landed,
  the node became something a user selects in the window — but nothing ever
  granted the second half, so adding a connector and meeting at a name produced a
  peer-id that could never be connected to. Inert in every shipped build; green in
  `e2e-webrtc-chat`, which passes `?webrtc_enable=1`. **Rule: when a capability
  becomes user-supplied, the user's act IS the decision — collapse the axes and
  keep only the fail-closed half.** Ask of any two-part gate: *which surface
  performs each half, and can the same person reach both?*
  [D3, D13, `HANDOFF-2026-08-14-webrtc-install-decision-and-the-meet-gate`]

- **AP23 — Asserting a dispatch instead of an effect.** A UI harness performs an
  action (click, keystroke, synthetic event) and then asserts on the outcome
  after a fixed sleep — treating "I dispatched it" as "it happened." When the
  action silently does not apply, the harness reports the *application* as broken,
  and every subsequent theory is about the app. The tell: a test step whose only
  evidence that it acted is that the call returned.
  *Incident (2026-08-14):* the meet-then-chat harness clicked "+ Shell" and typed
  in the same instant. A spawn click only **queues** an action — the window is
  created on the next frame — so there was no input element and nothing was
  typed. It presented as a post-reload Shell freeze and cost most of a session:
  five app-side causes (frame panic, reload loop, write storm, dead frame loop,
  dropped action) were investigated and refuted before the harness was suspected.
  **Rule: confirm the action from the app's own output before proceeding, and
  retry until it does; never assert on the echo of your own input** (the Shell
  echoes the line it is given, so asserting on scrollback growth after a
  `connector` verb passes whether or not the verb ran). This is the e2e's
  `poll_json`-not-`sleep(fixed)` rule extended from *waiting* to *acting*.
  [D13, `HANDOFF-2026-08-14-webrtc-install-decision-and-the-meet-gate`]

- **AP24 — Trusting a rig to have the property it was built to model.** A harness
  is constructed to reproduce an environment (a NAT, an offline origin, a slow
  link, a storage-denied context), and from then on that property is *asserted by
  construction* rather than measured. When the rig is subtly wrong, every symptom
  it produces is read as an application defect — and the symptoms are real, so the
  investigation is well-evidenced and entirely misdirected. This is AP23 one layer
  out: AP23 is a harness that did not do what it claimed, AP24 is an environment
  that is not what it claimed. The tell: the rig's defining property appears in its
  *setup script* but in no assertion, and no probe smaller than the application
  ever exercises the path.
  *Incident (2026-08-14):* the two-NAT traversal rig was red for most of a session
  and two app-level blockers were reported upstream — `429 bucket_full` and
  `addIceCandidate: Unknown ufrag`. **Both were symptoms of a defect in the rig's
  own NAT.** The routers accepted *unsolicited inbound* UDP, which means a
  conntrack entry was holding the exact reply tuple each peer's outbound punch
  needed; the outbound then lost its advertised port and was remapped, so both
  sides sent from ports the other had never heard of and the punch could never
  converge (measured: A advertised `10.89.3.2:60449`, sent from `:32941`). A real
  NAT drops that packet and keeps no state. Both "app bugs" vanished when the punch
  started landing, and the green run logs zero negotiation failures. What found it,
  after an afternoon of theorising about window sizes and candidate counts, was a
  **thirty-line bare UDP hole punch** between the same two containers — one socket,
  STUN, punch — whose `NO-PACKETS` moved the investigation out of the application
  in a single step.
  **Rule: prove the environment's path with the smallest probe that can carry it,
  before attributing a failure to the application** — the probe must share the
  rig's topology but none of its code. **And a rig must *measure* the property it
  models, as a control that fails the run.** Ours now probes its own controls (no
  direct path; two DISTINCT external addresses; host reachable through each NAT),
  because a rig that silently degrades does not merely stop testing — it "proves"
  the opposite of the truth (here: that host candidates traverse NATs). Note the
  second-order trap that let the bad rig look good: the first mapping test varied
  only the destination **address**, both observers on port 3478, and so called a
  symmetric NAT endpoint-independent. **Vary every axis of the property you claim
  to be measuring.** Corollary kept: an unjustified constant is worse than none —
  the negotiation window was widened 15s → 45s on a guess, changed nothing, and was
  reverted rather than left in as a talisman.
  [D13, `HANDOFF-2026-08-14-nat-traversal-works-and-what-it-cost-to-learn`]

- **AP25 — The operator surface is a surface, and no gate reads it.** Usage
  strings, flag spellings, refusal messages, make-verb names and default output
  paths are as much a contract as a wire format — and they drift *faster*, because
  nothing in the suite constructs them. Every test reaches the feature through its
  Rust API, so the printed help can teach a form the parser rejects and the suite
  stays green forever. The tell: a surface a human types or reads, with no test
  that types or reads it.
  *Incidents (2026-08-18, two shapes, which is what ratified it):* **(a)** the
  `registry` help printed `--bind NAME=PEER_ID`; the parser matched only
  `--bind=`, so the flag was silently dropped and the refusal read *"at least one
  --bind is required"* — **to someone who had just passed one** — while also
  omitting the `@ORIGIN` arch D10 had made mandatory. Following the printed help
  could not succeed. **(b)** nothing validated that a binding's target *is* a
  peer-id, so a directory slug typed where the id belonged emitted a fully
  **signed** binding, reported as success, whose only symptom surfaced on a
  *consumer's* machine as "the named peer-id carries no public key". Adjacent:
  `make federation` defaulted its output inside the directory `trunk` wipes, and
  publishing a registry had no `make` verb at all on a podman-only host.
  **Rule: a refusal must be assertable as a value, not merely as an exit code.**
  The fix is not a better string — both the right refusal and the wrong refusal
  exited 1, which is exactly how (a) survived. Parsing moved into
  `parse_registry_args`, which returns `Result<_, String>`, and four tests assert
  on the **message**. Any new operator-facing refusal owes the same. Corollary:
  **a fixture that could not exist in production hides the check that would have
  caught it** — the registry fixtures said `"2PEERTARGET"`, itself not a peer-id
  in any form. And: four of that audit's ten findings were found by *running* the
  tooling rather than reading it.
  [D8, D10, `AUDIT-NAMING-AND-PUBLISHING-ARC-2026-08-18`]

- **AP26 — A self-heal scoped to the instance, gating out the class.** A repair
  written for one instance of a failure, guarded by a condition that only that
  instance satisfies, does not merely fail to cover the rest of the class — the
  guard **prevents** the broad path from ever running, so the class is *less*
  reachable than if no repair existed. The tell is a narrow, cheap precondition
  in front of an expensive-but-general recovery: `if <the exact symptom I saw>
  { <the general fix> }`. The general fix is right there; the `if` is what
  stops it.
  *Incident (2026-08-24 → 27, `ecdeos.org`):* a domain re-keyed onto a new
  publisher identity, and every returning visitor kept asking the retired one —
  newest WASM, 404s, an app that reports healthy. A warm-boot reconcile already
  existed for this class and its comment stated the general principle correctly
  (*"the site-origin REGISTRY is a routing FACT, not a preference … stranded
  with no way to self-heal"*). But it re-fetched **only when the home peer's
  origin was unregistered** — it repaired *the origin for the peer you already
  have*, and could never repair *the peer you have being wrong*. The first cold
  boot had registered that origin, so the guard was false and the re-fetch never
  ran.
  **Two things this cost, and they are the reason it is catalogued rather than
  just fixed.** First, *the guard made the bug invisible in the log*: the
  identical console is produced whether the reconcile ran and compared the wrong
  pair or never ran at all (`unwrap_or(false)` collapses `None` and
  `Some`-without-the-key onto one branch), so **two documents independently
  concluded the reconcile had fired and the fix was a one-line field
  comparison** — a fix that would have shipped looking correct while healing only
  the minority whose origin seed had failed. The discriminator was a single
  absent `warn!` line, and it took a live console to settle.
  Second, the repair had a second half nobody had named: the overlay's
  navigation state persists its own `peer`, so correcting the session config
  alone leaves the user parked on the retired publisher **while the config
  reports healthy** — the original defect wearing new clothes.
  **And the first attempt at that second half repeated the anti-pattern one
  level down**: it re-pointed the *overlay* and left a Site Browser **window**
  (how `entitychurchfoundation.org` deploys) still on the retired peer, filed as
  a "known gap". A fix scoped to the surface the author was looking at is the
  same mistake as a reconcile scoped to the symptom the author had seen. The
  operator's correction is the rule: **a peer being replaced is ONE fact about a
  peer, not N facts about surfaces** — so it is recorded once
  (`src/adapters/storage/peer_supersession.rs`) and resolved at the single decode point every
  surface shares, which also covers surfaces that do not exist yet. A *sweep* of
  stored state was the obvious alternative and is unreachable: the recursive
  enumeration is arm-dependent and the async one drops directory entries at the
  worker boundary, so a sweep silently misses entries on one arm — AP26 a third
  time, in the repair for AP26.
  **Rule: write the reconcile at the width of the *class*, and when you
  supersede a narrow one, retire it rather than gain a sibling.** Two
  reconcilers with overlapping triggers is how the first came to hide the
  second. Corollary, earned twice here: **when two code paths produce a
  byte-identical observable, one of them must be made to say so** — the absent
  log line was the whole diagnosis.
  *Enforcement:* `rekeyed_domain_heals_on_next_boot` **and
  `…_window_surface`** (`tests/e2e_worker.rs`) run the identical scenario over
  BOTH deployment shapes — publish under one identity, cold-boot, re-key, retire
  the old tree, reload the same profile. Two surfaces because one surface is how
  this was got wrong. Each asserts **anti-vacuity** first (the boot was warm, the
  re-key was detected, a supersession was recorded), since every other assertion
  is also satisfied by a browser that merely cold-booted and never held the
  retired peer.
  *Corollary the proving cost, three times in one sitting:* **a selector that
  looks precise and is not, whose failure surfaces away from its cause.** A
  libtest substring filter also matched a longer fixture name (wrong surface
  booted, failure reported as a product bug); `--exact` then matched nothing
  because it compares the FULLY-QUALIFIED name, and **libtest exits 0 for "ran no
  tests"**, so the fixture became a silent no-op that passed its own status
  check; and publishing fixtures into the shared `dist/` broke the monolith's
  Phase 27 with *"publisher bound no signature"* — green when that phase ran
  alone. **Rule: a fixture asserts that it ran, and does not share a directory it
  did not create.**
  [D9, D16, `DESIGN-RESILIENCE-RECONCILIATION-AND-ENTITY-DOCTOR` §1.1a; arch's
  L14 — *a rule written at the width of the incident* — is the same shape seen
  from the spec side]

- **AP27 — Escalating analysis as a decision.** Presenting the settled consequences of the
  model as a menu for the operator. It reads as deference and functions as avoidance: it
  moves work that requires *reading the system* onto someone who is being asked to rule on
  it without one, and it launders "I did not finish the analysis" into "this needs your
  input". The tell is a decision list whose options can be closed by re-reading the
  requirements, the extensions, or the data model.
  *Incident (2026-08-27):* a six-item "decisions only the operator can make" list. Five
  collapsed on contact. Adoption granularity is **per entity** — it is in the store, it has
  a path, it has a hash, it changed — because that is what the model *is*, not a preference;
  the "atomic vs per-item" framing had invented a choice the system does not offer, and used
  the wrong noun for the one it does. The ownership line was **malformed**: there is no
  meaningful user peer yet, only our system peer and our publishing peers. DNS-shaped names
  needed a **rename**, because the only defect is a pattern implying enforcement we neither
  have nor want. Prerendered HTML is **not optional** if no-JS readers are supported.
  Retention depth was **unanswerable** as posed and needed the prior analysis first. The
  sixth was withdrawn as too poorly explained to be answered — our defect, not an open
  question.
  **Rule: if the analysis makes the design clear, it is not a decision — do the design.**
  Escalate when the answer genuinely turns on intent, cost the operator alone can weigh, or
  an outward-facing commitment. A real decision is recognisable; these were not.
  Corollary: **a "known gap" filed in a fix is usually this anti-pattern wearing a different
  hat** — see AP26, where the surface left unrepaired was booked as a gap rather than as the
  unfinished half of the work.
  [D9, `HANDOFF-2026-08-26-deployment-and-resilience-where-the-design-landed` §5]

- **AP28 — A hand-rolled standard mechanism, minus the safety option the reference
  implementation defaults to.** Re-implementing a well-trodden pattern from its *description*
  rather than from a canonical implementation, and thereby omitting the guard that the
  canonical version considers so essential it ships it on by default. The omission is
  invisible to review because the code matches the pattern's name and its happy path exactly;
  what is missing is the clause that only exists because the original authors hit the failure.
  *Incident (2026-08-27):* `assets/sw.js` implements network-first caching in ~50 well-reasoned
  lines with an extensive comment block — and no timeout of any kind
  (`grep -c setTimeout assets/sw.js` → **0**), so the cached shell one line below is reachable
  only when the network *rejects*, never when it accepts and stalls. Workbox — Google's
  reference implementation of the same strategy — exposes `networkTimeoutSeconds` and its
  `pageCache()` recipe sets it to 3 for navigations, with the documented rationale being
  verbatim the symptom we shipped: *"loading spinners spinning endlessly."*
  **Rule: when implementing a named pattern, read a canonical implementation's OPTIONS, not
  just its description — the options are where the field experience is recorded.** A pattern's
  defaults encode failures someone else already paid for; declining them is a decision that
  must be made deliberately and written down, not made by not knowing.
  Note the ladder position honestly: this is a **first** instance. D12
  (*read canonical sources*) is the discipline it is already an instance of; what is new is
  that "canonical source" includes the **API surface of a reference implementation**, not only
  specs and upstream docs.
  *Closed 2026-08-27:* `fetchWithDeadline` in `assets/sw.js`, at Workbox's own 3 s for
  navigations — the number borrowed rather than invented, which is the point of the entry.
  The mechanism is no longer code-read: `a_cached_shell_survives_a_blackholed_origin` was
  observed red on the unfixed worker (the reload never painted although the shell was
  cached) and green after.
  [D12, D23, `DESIGN-CODE-AXIS-RECOVERY-AND-BOOT-SLOTS` §1.1b, §2.1]

- **AP29 — A gate that counts prose.** A grep-based lint whose pattern matches the
  *documentation of* the thing it forbids as readily as the thing itself. It reports a
  violation in the file that has just been fixed — because the fix's comment names, by
  necessity, the raw call it replaced — and the cheapest way to make it green is to delete
  the explanation. **A gate that charges you for documenting its own rule teaches people to
  stop documenting it**, which costs more than the drift it was built to catch.
  *Incident (2026-08-27):* the first `tools/net-lint.sh` flagged
  `src/shell/deployment_config.rs` for a `fetch_with_str` that existed only in the doc comment
  explaining why the call had been routed through the bounded chokepoint, and counted a
  fourth `fetch(` in `sw.js` that was likewise a sentence. Fixed by dropping whole-line
  comments before counting (`flatten`) — deliberately **not** a strip-from-`//`-to-end rule,
  which would truncate any code line holding an `https://` literal and silently stop
  counting whatever followed it, converting a false positive into a false negative.
  **Rule: a text-matching gate is measured against its own documentation before it is
  trusted, and it is verified by MUTATION — reintroduce the violation and watch it fire —
  not by observing that it is green.** A lint that has only ever been seen passing has not
  been shown to do anything. This sits beside the suite's standing rule about a cheap check
  shadowing an expensive one; here the cheap check was fooled by the expensive one's
  write-up.
  [D9, D23, `tools/net-lint.sh`]

- **AP30 — A durable record of someone else's assertion, with no way to re-ask.** State
  adopted from a remote source (a deployment document, a registry, a peer's claim) is written
  down permanently because it is *expensive to rediscover* — and then nothing ever
  rediscovers it. The write path is conditional on a divergence that, by construction, occurs
  exactly once; after it fires, the premise is never re-examined again for the life of the
  profile. **The trigger is therefore not the rare event the record was designed for — it is
  an ordinary mistake at the source**, which is corrected in minutes and yet becomes permanent
  on every client that happened to load during the window.
  *Incident (2026-08-27):* `peer_supersession` wrote `retired → replacement` durably on a
  warm-boot identity divergence, with **no delete path, no listing and no expiry**
  (`snapshot()` existed with zero callers). A single misconfigured `/entity-deployment.json`
  would be adopted by every browser that booted while it was live and would *survive the
  origin being fixed*, because the adoption branch never runs twice. Recovery was
  clear-site-data — brick-matrix cell **#6 at E5**, introduced one row down by the fix for
  cell #5, which is the worked example behind S-9.
  **Rule: a durable record derived from a remote assertion must carry the path back to that
  assertion.** Re-check it whenever the source is in hand and drop it when the source
  contradicts it; "we already asked once" is not a reason, it is the defect. Two corollaries,
  both of which are where the naive version goes wrong:
  **(a) absence of evidence is never evidence** — no document, an expired D23 deadline, or a
  document that declines to answer must change nothing, or a truncated file becomes a way to
  wipe good state; and **(b) revalidate strictly after adopting**, because a legitimate second
  divergence looks exactly like a stale record until the adoption path has written its half.
  **Incidents 2 and 3 (2026-08-28, found on live production by devops, verified here) — the
  same rule in the CACHE shape rather than the RECORD shape, and it is now the dominant form.**
  AP30 was earned on a record *derived from* a remote assertion; these are durable *copies of*
  a remote artifact, gated on `is_none()`, which is the identical "we already asked once"
  defect one layer down:
  - **The app bundle** (`src/shell/views/games/mod.rs`): the catalog is refreshed once per
    window-open, the **bundle is fetched only when absent**. A returning profile therefore runs
    the app code it first downloaded, forever. Nothing upstream can compensate — `AppEntry`
    (`src/domain/apps/format.rs`) carries **no content hash and no version**, so two publishes with
    entirely different app code produce byte-identical catalogs (measured), while the 58-byte
    bundle pointer is the only thing that moves. The stale blob still resolves because a
    content hotfix does not prune, so nothing 404s and the failure is **completely silent**:
    `boot_load: complete`, frame loop armed, every fetch `ok`, week-old app on screen.
  - **The deployment config** (`src/shell/app/mod.rs` ~1875): `deployment_config::fetch()` runs only when
    `durable.is_none()`. A warm boot therefore never re-reads `/entity-deployment.json` and
    **cannot report on its own routing document at any level** — no `applied`, no `unreachable`,
    no `not served`. The precedence rule it implements (persisted > fetched > build-time) is
    deliberate and defensible; *never looking again* is the part that is not.
  - **And the catalog on the line above is the tell: we already fixed this exact bug once.**
    Its comment reads *"this used to fetch only when absent, so apps added after the first
    visit NEVER appeared."* The repair landed on the file carrying **metadata** and not on the
    file carrying **the app**. A fix applied to one instance of a pattern, in a diff that
    stared at the second instance, is the strongest argument in this catalog for promoting
    this from an anti-pattern to a discipline.
  **Incident 4, found by the audit these three triggered, and it is the one that indicts us.**
  `domain/content_site/cache.rs` exists *specifically* to answer "is my cache stale?" — its own doc
  comment says so, and `manifest_hash_hex` is documented as *"what a later revalidation compares
  the re-fetched manifest against to decide unchanged-vs-changed."* **There is no later
  revalidation.** `read_provenance` has two non-test callers and both only render the value in
  the UI; nothing compares `pinned_root_hash` to decide anything. The instrument was designed,
  built, correctly documented, and wired to a **label**. That is the same failure as this
  entry's original incident, where `snapshot()` existed with zero callers — **twice now we have
  built the mechanism and not connected it to a decision.** Building the instrument is not the
  work; *making something branch on it* is the work.
  **ROOT CAUSE, established by full inventory (`reviews/AUDIT-2026-08-28-CACHE-FRESHNESS-…`):
  every cache we designed AS a cache has a freshness model; the one that became a cache by
  accident has none, and it sits on top of the ones that are correct.** The durable entity store
  is conceived of as *the tree, the single source of truth* — true for state we own, and it
  quietly stopped being true when we began writing other people's artifacts into it under
  `/{me}/{foreign}/…`. Three consequences, all observed: **(i)** the presence check
  short-circuits the layers that are right — `Freshness::Mutable` → `no-store` is correct and
  its comment names this exact symptom, but it never runs because no request is issued;
  **(ii)** with no shared entry point owning the trigger, it is re-decided at every call site
  and the six consumers disagree; **(iii)** the wrong answer is the natural one to write —
  `if cached.is_none()` is correct for immutable content and the store gives no signal that this
  path holds someone else's mutable artifact. **This is why it recurs per app, per site, per
  feature, and why a reminder will not fix it: it is a missing abstraction, not carelessness.**
  The fix is to move the trigger to the layer that already owns freshness, and give the
  provenance ledger a reader.
  **PROMOTED to D24 on 2026-08-29**, in the change that landed both enforcement points it
  named — `an_app_republished_under_a_stable_identity_reaches_a_returning_profile` (observed
  **red** on the unfixed tree, green after) and `tools/foreign-cache-lint.sh` (observed firing
  on a deliberate violation). The lint that shipped guards the **module boundary**
  (`content_site::foreign_cache` is the only door to the per-artifact fetchers) rather than the
  guard *shape* this entry proposed: the shape rule is the true one and an unreliable grep, and
  **AP29** is this catalog's own entry for a gate that counts prose. The entry stays here as the
  incident record; **D24 is the rule.**
  [D16, `src/shell/views/games/mod.rs`, `src/shell/app/mod.rs`, `src/domain/apps/format.rs` `AppEntry`,
  `src/domain/content_site/cache.rs`, `reviews/AUDIT-2026-08-28-CACHE-FRESHNESS-EVERY-COPY-OF-SOMEONE-ELSES-BYTES.md`,
  meta `ROUTING-2026-08-28-THE-BUNDLE-IS-FETCHED-ONLY-WHEN-ABSENT.md`]
  *Closed 2026-08-27:* `peer_supersession::{forget, revalidate, stale_against}` +
  `Peers::remove_and_wait`, gated by `a_supersession_the_domain_contradicts_is_dropped` —
  observed red on the unfixed tree, and falsified a second time by neutering only the
  *durable* half of the drop, which reds the count assertion alone. Cell #6 → **E1**.
  This is D9's third clause (*every persisted entity → writer / reader-at-boot / GC story*)
  applied to remotely-derived state, where the "GC" is a re-derivation rather than a sweep.
  Ladder position, honestly: **first instance**. The rollback pin's TTL (S-3) is the same
  shape but was caught by analysis, not by a bug, so this stays an anti-pattern and is not
  claimed as a discipline.
  [D9, D16, `AUDIT-REKEY-RECONCILE-2026-08-27` F2, `src/adapters/storage/peer_supersession.rs`]

- **AP31 — A gate that is green by inheritance.** A test asserts against a build artifact
  that the target running the test does not produce. It passes for everyone who happened to
  run the other target first, and fails the moment someone runs it clean — so its record of
  greenness measures the developer's shell history, not the code.
  *Incident (2026-08-27):* `the_app_reports_the_build_it_is_running` (the C5 gate) asserts the
  app's logged build id against the `entity-build` stamp in `dist/index.html`. `make wasm` and
  `make wasm-release` both end in `./tools/build-stamp.sh`; the `make e2e-worker` build line
  did **not**, so the gate was green only on a `dist/` left behind by an earlier `make wasm`,
  and a clean `make e2e-worker` red it with *"tools/build-stamp.sh did not run."* It was
  reported green in the session that introduced it.
  **Rule: a gate must be run from a clean invocation of the target that owns it, before it is
  reported.** Where a gate needs a build step, that step belongs in *every* build path that
  feeds it — not in the one the author happened to use. The generalisation of the suite's
  existing `SKIP_BUILD=1` warning: that rule names one way to inherit a stale `dist/`; this is
  the same failure arriving through a target that never built the thing at all.
  [D10, `Makefile` `e2e-worker`, `tools/build-stamp.sh`]

- **AP32 — A diagnostic whose answer can come from the thing it is auditing.** A probe reads
  through a layer it is supposed to be checking, so the layer can satisfy the probe with its
  own stale copy. The report then says *"everything agrees"* — the most dangerous output a
  diagnostic has, because it is the one that stops the investigation.
  *Incident (2026-08-27):* the System Recovery version panel compares the running build with
  "what the origin serves now". `/index.html` is not a hashed asset, so `sw.js` routes it
  through `networkFirst` — which since C2 falls back to the **cached shell** when the origin is
  slow. On the exact failure being diagnosed (a stale worker, a slow or black-holing origin)
  the comparison would have been answered out of the cache under audit and reported
  *"you are running the current build."* A user acting on that stops looking, or clears site
  data on the wrong theory — the E5 action this work exists to prevent.
  **Rule: a diagnostic states the provenance of every value it compares, and reports
  INCONCLUSIVE rather than agreement whenever a value could have come from the layer under
  test.** Prefer a signal that cannot be spoofed by that layer: here the service worker's own
  `waiting` registration, which is definitive, needs no network, and is the observed form of
  the claim the console had previously only asserted. The panel now says "inconclusive — a
  service worker is controlling this page and its network-first leg falls back to the cache"
  whenever a controller is present, and reserves "current" for the uncontrolled case.
  *Related:* the suite's standing rule that a cheap check must not shadow an expensive one.
  This is its read-side twin — a cheap check shadowed by the cache it was meant to inspect.
  [D7, D13, `index.html` recovery console, `the_recovery_console_survives_a_blackholed_origin`]

- **AP33 — A report that is right for the case it was written for, reached by a case it
  misdiagnoses.** A user-facing string is authored against one concrete incident, is
  accurate and helpful for it, and then becomes the default answer for every *other* way of
  arriving at the same code path. It satisfies D13 — the state is reported, the surface is
  not blank, a gate asserting "it says something" goes green — while telling the user a
  false cause and, worse, an actionable-sounding false remedy. **A wrong report is more
  expensive than no report, because it is acted on.**
  **Scope, narrowed 2026-08-28 after the operator pushed on it — the correction matters and
  the rule survives it.** The challenge was *"if something's published, why is it saying that?
  Your lookup isn't right or something."* Checked: `err_no_manifest_foreign` is reachable from
  one place and only on `ResolveError::ManifestMissing`, so it **cannot fire for a site that is
  published and looked up correctly** — there is no lookup bug behind it, and the *observation*
  half of both strings was true in every state measured. **It is the cause-and-remedy half that
  is inherited from the case the string was written for.** State the observation freely; it is
  the diagnosis and the "go do X" that need the distinguishing fact in scope.
  *Incidents (both measured 2026-08-28, `a_pulled_demo_site_is_reported_not_blank`):* a
  publisher stops carrying the site a deployment names as its home — B-7, and a live shape,
  since two production domains declare a remote home named `demo`. Both surfaces report, and
  **both misattribute the cause.** A returning visitor gets
  `contentsite.offline_source_unreachable` — *"this site's source is unreachable, showing its
  cached outline"* — over a fully-navigable stale copy, when the origin in fact answered
  promptly with a 404 and the source is not unreachable but *withdrawn*; the user sees a
  working site that is a ghost. A first-time visitor gets
  `contentsite.err_no_manifest_foreign` — *"this site belongs to another peer and is probably
  hosted on its own domain — open it there"* — which was written for a shared link to
  somebody else's site (measured 2026-08-24) and is right there, but here names **this
  deployment's own publisher, on the origin the user is already looking at**, and so sends
  them away from the only place the site could ever have been.
  Neither can say the true thing — *the publisher of this deployment no longer carries this
  site* — because the resolve path collapses **withdrawn** (the origin answered, 404),
  **unreachable** (nothing answered) and **retired** (the identity moved) into one
  `ResolveError::ManifestMissing`, and does not know the home came from a deployment document.
  That is the tell: **the string is chosen by where the code failed, not by what the caller
  was trying to do**, so a second caller inherits the first one's diagnosis. The fix is
  therefore not a rewording — it is the missing distinction
  (`DESIGN-CONTENT-AVAILABILITY-AND-DEPLOYER-POLICY` §5.1), which is also the prerequisite for
  every deployer-configurable policy on the same path. A rewording without it just moves the
  guess.
  **Rule: when a report names a CAUSE or offers a REMEDY, the fact that distinguishes the
  cases must be in scope at the point the string is chosen — otherwise report the observation
  and not the diagnosis.** "Nothing is published at 'demo' on this origin" is always true;
  "…so open it on its own domain" is not. And when a gate asserts only that a surface speaks,
  say so in the gate — a green "it says something" must not be read as "it says the right
  thing." Same family as AP32 (a diagnostic that reports agreement it cannot support), one
  layer out: there the wrong answer came from the wrong source, here from the wrong case.
  **Corollary, operator 2026-08-28, and it corrects how D13 was being applied here: reporting
  the state does NOT mean reporting it to the user, on the surface, now.** *"Maybe the other ten
  sites are working fine, but one is off. Does that need to rise to the occasion and harass the
  user on every reload?"* A report has an **audience** and a **salience**, and both are part of
  the design: the home site of the deployment you are standing on is high-salience to the user
  (there is nothing else to look at); the eleventh entry of a directory listing is a log line
  for the operator. A surface that cries wolf trains people to ignore it, and then the one
  report that mattered is ignored too — **a report nobody reads costs more than no report.**
  Same prerequisite as everything else in this entry: the two cases are one `ManifestMissing`
  today, so nothing downstream can give them different salience even if it wanted to.
  [D13, D19, `src/base/i18n.rs` `contentsite.err_no_manifest_foreign` /
  `contentsite.offline_source_unreachable`, `a_pulled_demo_site_is_reported_not_blank`]
  **Incident 2 (2026-08-28) — the same defect in a LOG line, and it cost a reader two round
  trips.** `boot_load: remote home has no registered origin` (`src/shell/app/mod.rs` ~2384) fires
  whenever there is no deployment-config entry and `ENTITY_HOME_ORIGIN` is unset — **including
  on a completely healthy profile**, where the origin was persisted on an earlier boot and
  every fetch succeeds. The warning *states its own escape hatch* (*"it will only resolve if
  the origin is persisted/registered elsewhere"*), which is an admission that at the point the
  string is chosen the code **cannot tell the healthy case from the broken one** — exactly this
  entry's rule, one surface out from the user. A devops seat debugging a live production
  staleness bug read it as the cause and reported it as such; the actual defect was elsewhere
  (AP30 incidents 2–3), and the WARN was firing on the working path the whole time.
  **The corollary above is not only about user-facing surfaces: a log line has an audience and
  a salience too**, and its audience is the person debugging an incident at their least
  skeptical. A warning that fires on the healthy path trains readers to ignore it — and the
  cost is not the ignoring, it is the two hours spent chasing it the one time they don't.
  Either establish the distinction (is the origin resolvable *now*?) before choosing the
  string, or drop it to `debug!` and state the observation without the diagnosis.
  *Closed 2026-08-29, by the first route.* Boot now performs the authoritative read
  (`get_entity_async` on the origin path — **not** the sync mirror, which is unsubscribed for
  that prefix at boot and would answer `None` for every profile, turning the fix into the same
  bug with more code) and picks between a `debug!` *"registered from an earlier boot"* and a
  `warn!` *"NO registered origin… this home cannot resolve."* The warning kept its teeth: the
  broken case still warns, and it now says something that is only true when it is true. Note
  which half of AP33 this closes — the **log** incident, where the distinguishing fact was
  cheaply available. The **user-facing** half (incident 1) still cannot be fixed by rewording:
  it needs the withdrawn/unreachable/retired split, which does not exist yet.

- **AP34 — A gate whose POPULATION excludes the failing configuration.** Not a weak
  assertion and not a stale artifact: the assertions are right and the rig is clean, but the
  one variable that decides the outcome is held at a single value across every run. The gate
  is then green *by construction*, forever, and its greenness is evidence about the value
  that was chosen and about nothing else.
  *Incident (2026-08-28):* every WebRTC gate in this repo was Firefox↔Firefox —
  `browserName: "firefox"` in all six `tools/e2e/webrtc-rung1/spike_*.py` and
  `selenium/standalone-firefox` as the only image. Engines disagree about the data channel's
  `maxMessageSize` by four orders of magnitude, and Firefox is the value at which the app's
  oversized writes cannot fail. So when a real Android(Chrome) → desktop(Firefox) transfer of
  a 6.5 MB photo stalled after one progress line, `make e2e-webrtc-file` was green — and had
  never had the *ability* to be otherwise. **No WebRTC behaviour of this app had ever been
  executed against a second engine.** Adding one (`ENGINE_A`/`ENGINE_B`, `img_for`) reproduced
  the operator's stall on the first run, and the negotiated ceiling printed **262144 on both
  sides** where Firefox↔Firefox prints ~1 GiB.
  **Rule: when the substrate has more than one implementation, a gate that fixes the
  implementation is a gate over one population — say so where it is defined, and cover the
  MIXED pair, not a second monoculture.** Mixed is the load-bearing part: two Chromes agree
  with each other exactly as two Firefoxes do, and a phone talking to a laptop is neither.
  Distinct from AP31, which is green because of an artifact another target left behind — this
  one is green on a clean run of its own target, which is why nothing in the AP31 rule catches
  it. Same shape as D10's "green tests ≠ a working app" one level down: there the loop was
  missing, here the *variable* was.
  [D10, `Makefile` `e2e-webrtc-file-crossengine`, `tools/e2e/webrtc-rung1/rung1_repro.sh`
  `img_for`, `spike_meet_then_chat.py` `caps_for` — which prints the engine the grid actually
  started, because a mixed run that quietly came up same-engine would re-earn this entry]

- **AP35 — An undeclared ceiling at a layer boundary, with the error thrown away.** A lower
  layer has a hard limit the layer above cannot see, the caller is sized against a *different*
  budget that happens to share the word "frame", and the write that violates it fails into a
  discarded `Result`. Each of the three is survivable alone; together they convert a size
  violation into an unbounded wait, which is the one failure with no report and no timeout.
  *Incident (2026-08-28):* the broker's port→data-channel pump was
  `if open { let _ = dc.send_with_u8_array(&bytes); }` — one `send()` per port message, no
  size check, no `maxMessageSize` read anywhere in the codebase, no fragmentation. Above it,
  `file_offer.rs` sizes a pull at `GET_BATCH_SIZE` = 16 chunks ≈ **4 MiB**, documented as
  *"well inside the 16 MiB frame budget"* — the **entity protocol's** frame budget, not the
  transport's, which a Firefox↔Chrome pair negotiates at **262144**. `CHUNK_SIZE` is
  `256 * 1024`, so even one chunk plus its envelope was over. The throw was discarded, so the
  puller waited on a response that could never come: *"starting chunk 0 out of 26"*, then
  silence, forever.
  **Rule: a transport either carries what it is handed or reports that it cannot — never
  both-and-neither. Prefer making the limit invisible to the layer above (fragment) over
  publishing it upward (a size the caller must respect), and NEVER discard the `Result` of a
  platform write.** The fix here could be transparent precisely *because* the layer above is a
  byte stream — `PortReader` feeds `entity-wire`'s 4-byte length prefix and already carries a
  `leftover` — so message boundaries on the carrier had no semantics and splitting needed no
  header, no reassembler and no wire change. **Check that before reaching for a protocol
  version.** A failed send is not a lost message but a hole in a stream, so it closes the
  channel: an unrecoverable transport error the layers above already report beats a hang they
  cannot see. And the corollary the operator's report earned: *do not fix this by lowering a
  constant* — a number that happens to work on one pair is how it comes back on the next.
  [D9, D14, `bindings/wasm-worker-proxy/src/webrtc_session.rs` `PortPump` /
  `outbound_piece_size`, `make e2e-webrtc-file-crossengine` (mutation-checked: red on the
  unfixed pump, green on the fixed one, same rig)]
- **AP36 — One predicate standing in for two questions.** A single test guards both *may we
  ACQUIRE this?* and *may we ADOPT it?*, and answering the first with the second silently
  withholds everything the acquisition was also good for. The tell is a guard whose *name*
  answers one question and whose *position* answers another.
  *Incident (2026-08-30):* `deployment_config::fetch()` sat inside boot's `!home_is_local`
  gate. `home_is_local` is a correct and load-bearing answer to *may we adopt the document's
  home?* — an empty `peer_id` is the system-peer sentinel, so adopting it every boot would
  overwrite a user's deliberate local home. It is not an answer to *may we read the domain's
  document at all?*, and because it stood in for one, a local-home profile never adopted a
  moved origin (map-B1's repair reached the deployed domains and nobody else), never
  revalidated a supersession record (boot audit B-5), and emitted **no line at any level**
  about the document — which is why a devops seat could look, see nothing, and be right.
  **This is the third instance of the same shape in one audit thread**, which is what makes it
  a catalog entry rather than a bug: `put_if_absent` stood in for *did the user set this?*
  (AP30's origin half), a presence check stood in for *do I hold the CURRENT bytes?* (D24), and
  `home_is_local` stood in for *may we read?*. Each time the fix was the same move — put the
  guard on the **decision**, never on the **acquisition** — and each time the wrong version
  read as the conservative one.
  **Rule: when a guard is about to skip work, name the question it answers and check that
  every consequence of skipping is downstream of THAT question.** The consequences here —
  origins, revalidation, reportability — were about other peers, other records, and the
  operator; none of them were about this profile's home.
  [D24, AP30, `app.rs` `boot_load` (the fetch is unconditional; `!home_is_local` guards only
  the adoption), `make e2e-worker T=a_local_home_profile_reads_the_deployment_document`]
- **AP37 — A gate's diagnostic half, unmaintained by the compiler.** A gate greps the captured
  log for a string it does not assert on — a `println!`, a counted "signature" — and when the
  string moves, nothing goes red. The gate keeps passing while the artifact it exists to
  produce quietly becomes empty.
  *Incident (2026-08-30):* the re-key gate collects and prints every
  `remote home has no registered origin` line, described in its own comment as *"the
  reproduction signature, the same shape as the operator's captured console"*. C1 rewrote that
  line to `has NO registered origin` in a different commit. The filter is
  case-**sensitive** and is a `println!`, so the suite stayed green at 38/0 and the gate began
  reporting **zero** occurrences of the thing it was built to characterize — for the incident
  it was built for.
  **Rule: a string a gate reads is a coupling whether or not it is asserted. Either assert it
  (so a rename reds) or match on the part that cannot move; and when you change a log line,
  grep the test tree for it in the same diff.** Same family as AP31 — a gate that says
  something it has not earned — but the failure is in the *reporting* half, which no
  pass/fail rule reaches.
  [D18, `tests/e2e_worker.rs` `rekey_scenario`]
- **AP38 — An anti-vacuity guard that hides the gate behind it.** A gate asserts its staging
  first (*"this run really was the scenario"*) and its product claim second, which is correct
  ordering — and it means the **falsification run only exercises the guard.** The product
  assertion, the one the gate exists for, is never observed red, so it is a claim with a
  passing test in front of it.
  *Incident (2026-08-30):* `a_moved_origin_reaches_a_returning_profile` was neutered by
  reverting `adopt_deployment_origin` to `put_if_absent` semantics. It went red — on
  *"the boot never reported `Updated`"*, the anti-vacuity assertion. Only after suppressing
  that assertion and re-running the same neuter did the real one speak: *"the returning profile
  stayed on the old one. Player body was 101 character(s)"* — the stale bundle, still on
  screen. Had the falsification stopped at the first red, a gate whose content assertion was
  (say) matching an empty string would have looked mutation-checked.
  **Rule: a gate with N independent assertion tiers needs N falsification runs, or you have
  only observed the outermost one. Record which tier each red came from.** The cheap technique
  is to short-circuit the outer assertion (`true || guard`) and re-run the SAME neuter, so the
  two reds are known to come from one defect.
  [D18, AP31, the falsification log in
  `docs/plans/PLAN-2026-08-29-THE-CHANGE-MAP-EVERY-CHANGE-AUDITED-AND-ITS-GATES.md` §7]
- **AP39 — A test double that misreports WHICH failure it is producing.** A stub returns a
  plausible-looking error of the wrong *kind* — the right words in the wrong variant. It is
  invisible for exactly as long as the code under test collapses those kinds together, and it
  becomes load-bearing the moment somebody stops collapsing them: the new behaviour is then
  untestable, or, if the assertion is written to match the double rather than reality, the
  suite proves the opposite of the truth and looks rigorous doing it.
  *Incident (2026-08-30):* `FixtureBinSource` (`http_poll`'s own test source) mapped a path the
  fixture does not carry to `PollError::Decode(format!("404 {url}"))` — a string that says 404
  while the variant says *"the bytes did not decode"*. `PollError` distinguishes those on
  purpose, in a doc comment that says *"collapsing the two is how 'withheld' and 'unreachable'
  arrive as the same value"*. Harmless while `resolve_closure_via` discarded the error anyway;
  the moment C2 made the decode point preserve it, the new `an_origin_that_answered_404_is_a_
  withdrawal_not_an_outage` failed **against correct product code**. Its sibling double in
  `foreign_cache` had it right (`PollError::NotFound(404)`), which is how the diagnosis was one
  minute rather than an afternoon.
  **Rule: a double must be honest about the distinction under test, and about every distinction
  the type it fakes draws — a stub is an implementation of a contract, not a convenience.**
  When a variant exists to be told apart from another, no fixture may produce the two
  interchangeably. Check the doubles before changing the meaning of an error type, and prefer
  one shared constructor (`poll_error_for_io`) over per-fixture guesses.
  [D18, `src/domain/content_site/http_poll.rs` `FixtureBinSource`, `poll_error_for_io`]
- **AP40 — Splitting a collapsed value, and giving the strongest claim to the widest bucket.**
  A change exists to stop conflating outcomes; it introduces distinct variants; and its **own
  new mapping** then hands the most specific, most actionable statement to the `_ =>` arm. The
  split reads as a correction and ships the same defect one boundary over — with the extra
  hazard that everyone now trusts the value, because it is typed.
  *Incidents (2026-08-30, both found auditing the session that introduced them, hours apart):*
  **map-B3** split *"is there a deployment document"* into four states and then mapped **every**
  non-2xx to `NoDocument`, whose message is *"this deployment runs on build-time defaults **by
  choice**"* — so a CDN 502 reported the deployer's *intent*. **map-C2** split *"the site is not
  here"* by whether the origin answered, and then treated every answered-404 on a foreign site as
  a withdrawal — regressing the `?site=` deep-link case (*we asked a host that never had it*)
  that the message family it replaced had been earned on. In both, the rule was already written
  down in this repo (`PollError::NotFound`: *"Only 404/410 map here, deliberately"*) and imported
  incompletely.
  **Rule: in a split, the narrowest input gets the strongest claim and the default arm gets the
  weakest. Enumerate the inputs that reach each arm and ask what each one licenses you to
  say — a `_ =>` that produces a specific diagnosis is the smell.** And prefer an evidence test
  over a status test: C2's fix is *"assert a withdrawal only where something vouches this origin
  is where that peer publishes"* — a held copy, or the deployment's own declaration — which is a
  fact we have, where "it answered 404" is not.
  Same family as AP33 (a report right for the case it was written for, reached by a case it was
  not); AP40 is the *manufacturing* step, and it is where to look first after any "we now
  distinguish X from Y" change.
  [D13, AP30, AP33, `deployment_config::classify` + `declares_no_document`,
  `views/content_site/model.rs` `error_output`,
  `a_withdrawn_foreign_site_we_never_held_is_not_claimed_as_a_withdrawal`]
- **AP41 — A timing-dependent read, CACHED as if it were a fact.** A surface reads durable
  state once, at construction, through an accessor whose answer depends on *when* it is
  called; stores the result in memory; and never reads again. The surface then spends its
  entire session acting on a value it invented, while the real one sits in the tree — and the
  failure is *silent by construction*, because a default is a legitimate value and nothing
  distinguishes it from an answer.
  **Do not assume this is confined to the arm where the accessor is obviously wrong.** The
  incident below was filed as Worker-only on exactly that reasoning, and a falsification run
  refuted it: on the Direct-IDB arm the store fills from IndexedDB *while the constructor
  runs*, so the same read is **racy** rather than reliably correct — measured as a 1-in-3
  flake, and neutering the fix turns **both** arms red. **Structural on one arm, intermittent
  on the other** is the general shape, and the intermittent one is the shipped default, which
  is where it hurts. **The "control" that cannot fail is the thing to falsify first** — this
  one was written as a no-op assertion and turned out to be the finding.
  **This is NOT the known "subscribe the prefix you read" rule
  (`feedback_worker_cache_get_needs_subscription`), and applying that rule would not have
  fixed it.** Two reasons, and both had to be true: the read happens *before* the subscribe
  in the same synchronous block (`SiteOverlay::new` reads at `:75` and subscribes at `:88`;
  the window factory does the same), and `observe` is asynchronous, so **even a correctly
  ordered subscription cannot make a same-tick read authoritative.** Subscription fixes the
  *next* read. The bug is that there is no next read.
  *Incident (2026-08-30):* `ContentSiteModel::initialize` read the persisted
  `ContentSiteState` — and the `home_site` config it derives its fallback from — with the
  sync `Peers::get_entity`. On the Worker arm both answered `None`, measured with the
  `audit-worker-reads` lamp on a `warm-durable` boot. Every returning reader on `?worker=1`
  was silently put back on the **build** default (`demo`, peerless), which renders
  *"No site manifest at 'demo' (peer: …)"* — an availability defect that presented for a day
  as a narrow re-key regression, because the only two gates that read navigation state back
  on that arm were re-key gates.
  **Rule: if a read can be empty for reasons of timing rather than of truth, you may render
  from it but you may not RETAIN it. Either read authoritatively (`get_entity_async` /
  `tree_listing_async`, subscription-independent on both arms) or re-read when the source
  becomes readable — and say which of the two you did.** The corollaries the fix is built
  from, because the naive repair introduces two new bugs: **a read that FAILS is not an
  answer** (keep what you have — AP30 corollary (a); `Hydration::Unheard`), and **a write
  that lands during the round-trip is newer than it** (do not drag the user backwards —
  `nav_generation`). And do not report the outcome as a `bool`: *"we restored your
  location"*, *"you never had one"*, *"we could not tell"* and *"you moved first"* are four
  facts, and collapsing them is AP40 (the first draft of `Hydration` did exactly that).
  **Counter-example worth keeping in view:** `SettingsModel` has the same cold read and is
  *not* broken, because it re-reads on every render — it self-heals by accident, which is
  why "it works in Settings" was never evidence about anything else.
  **Eight window models share the retaining shape** (`content_site`, `shell`, `entity_tree`,
  `knowledge_base`, `query_console`, `execute_console`, `peer_connections`, `chain_trace`).
  **All eight are fixed as of 2026-08-31**, the last six through
  `crate::window_hydration::durable_hydration_job` — which owns the three traps so six call
  sites cannot get them subtly different, and leaves each surface only its own adopt.
  **The axis is RETENTION, not persistence, and the difference is measurable rather than a
  matter of taste.** *Eleven* surfaces persist per-window state; the three that are not in this
  class (`theme_editor`, `games`, `programs`) each read through a per-call accessor
  (`read_state`, `view_state`, an inline read in `render_dom`) instead of caching into a field
  at construction, so a cold read that answers nothing is corrected by the next frame — the
  `SettingsModel` shape. **That is a property of today's code and not a guarantee:** turning
  one of those accessors into a cached field for a frame budget would move it into the class
  silently, which is why `tests/window_hydration_census.rs` pins the `ReReads` rows too.
  **The class now has an enforcement point, which it lacked while it had only one repair:**
  `WindowView::hydrate_durable` is a defaulted trait method that `WindowManager::spawn` calls
  for **every** window it creates (`spawn_offers_every_window_the_durable_hydration_step`,
  falsified by deleting the call). The content-site repair originally called its own
  `spawn_hydrate_durable` from inside its factory, which made *"windows get a hydrate step"*
  something the next window author had to remember — put a class's repair on the class's
  construction path, not in each member.
  **The Shell's instance was DESTRUCTIVE, and the axis is the SEED, not the read.** Repairing
  the read is only half of this pattern. Where the other seven models seed a missing default
  through `Peers::seed_state_if_absent` (→ `put_if_absent`, a real store-level op, so a missed
  *mirror* read costs nothing), `ShellModel::initialize`'s else-branch was an unconditional
  `dispatch_write` of the default — and on the Worker arm the sync read **always** misses, so
  merely *opening* a Shell overwrote the persisted `wd`/`history`/`draft`. That is data loss,
  not lost session state, and no later hydration can undo it: by the time the authoritative
  read lands the bytes are gone. **Check the absent-branch before the present-branch** — AP36's
  rule applied to a seed: put the guard on the decision (*is there really nothing here?*),
  never on the mirror read standing in for it. Note this half **cannot be gated natively** (one
  store, authoritative read — repaired and unrepaired behave identically), so its only gate is
  the Worker-arm e2e; a native decision-table test here would be vacuous (AP31).
  **A surface holding SESSION-ONLY display state must merge, not assign.** `ShellState` carries
  the persisted fields and `scrollback` (never written by `to_entity`) in one struct behind one
  decode path, so `*inner.lock() = from_entity(&e)` — the shape the other models use — would
  adopt the persisted half *and blank the screen*. AP41 pointed the other way: there we retained
  what we should have re-read, here we would re-read over what we should have retained. Same
  rule underneath: **session-only state is never reconstructed from a durable read.**
  **What makes this reachable for window models is not obvious and took a wrong turn to find:**
  a reload restores **no** windows at all (`app.rs`: *"No default window spawn. A Chrome/Full
  boot opens ZERO windows"*), but **window ids restart at 1**, so a re-opened window inherits
  the previous session's `workspace/windows/{id}/state` — and the `surface=window` deployment
  shape re-spawns window 1 on every boot and reads it every time.
  [D13, D15, D16, AP4, AP30, AP31, AP36, AP40, AP44, `window.rs` `WindowView::hydrate_durable`
  + `WindowManager::spawn`, `views/content_site/model.rs` `hydrate_durable`,
  `views/shell/model.rs` `hydrate_durable`,
  `a_returning_reader_is_still_on_the_page_they_left_on_the_worker_arm`,
  `a_shell_window_returns_to_its_working_directory_on_the_worker_arm`,
  `spawn_offers_every_window_the_durable_hydration_step`,
  `docs/plans/AUDIT-WORKER-ARM-NAVIGATION-2026-08-30.md`]

- **AP42 — A durable slot keyed by a REUSED id, decoded without asking what wrote it.** Two
  facts that are individually fine compose into a silent cross-read: an identifier is handed
  out again after a restart, and the state it keys outlives the thing that wrote it. The
  decoder then reads whatever is in the slot **by field name**, so an entity written by a
  different *kind* of thing is adopted field-by-field wherever the two happen to agree — no
  error, no log line, and a default is indistinguishable from an answer (AP41's silence, from
  the other direction).
  *Incident (2026-08-30, latent — measured, not yet observed in production):* window state
  lives at `workspace/windows/{id}/state`; `WindowManager::new` restarts `next_id` at 1 every
  session, and **a reload is not a close** — only `Action::CloseWindow` removes window state
  (`app.rs:3149`, D9 satisfied *there*) — so the entity at window 1's path on this boot was
  written by whatever window held id 1 on the last one, **of any type**. The Entity Tree and
  the Knowledge Base both persist `expanded_paths` and mean different things by it (entity
  paths vs. doc-tree folders), and the Entity Tree adopted the KB's: measured at the adoption
  site, `pending_expand_restore == {"guides", "guides/testing"}`.
  **Report the severity honestly, and this one is LATENT, not live.** The adopted set is inert
  today for two reasons that are coincidences rather than guarantees: KB folder paths are
  relative while tree paths are `/{peer_id}/…`, so no key matches; and `restore_expanded` is
  **additive** (it sets `expanded = true` on a hit and never collapses), so a non-matching set
  is a no-op. Neither is enforced by anything. `expanded_paths` is also the *only* field name
  shared across the eight decoders today — which is a fact about today's field names, not a
  property of the design.
  **Rule: when a slot's key can be reused, the thing in it must say what it is, and the reader
  must check.** Here the discriminator already existed and was being thrown away — every
  window state is stamped `Entity::new("app/state/{type}", …)` — so the fix was to read the
  field, not to invent one: `if entity.entity_type != STATE_TYPE { return <no persisted
  state> }` in every decoder, with the type literal promoted to a `STATE_TYPE` constant
  so `to_entity` and `from_entity` cannot drift apart. Note the answer for a foreign entity is
  the model's **"no persisted state"** value, which is not always `Default` (the Shell's is
  `initial("")`).
  **Corollary, and it is the half a type guard CANNOT deliver: two window types must not share
  one state type.** The guard separates readers that disagree about their type; it is blind to
  two windows that agree. `ProgramsWindow` persisted `AppViewState` under the Apps window's
  `app/state/games_view` at its own `window_state_path`, so a Programs window inheriting an
  Apps window's id decoded it and read a `selected` naming another set's app as a program key.
  Programs now carries `app/state/programs_view` and the shape is shared through
  `from_entity_as` / `to_entity_as` — **a shared codec is fine, a shared slot is not.** The
  gate asserts type distinctness *before* the cross-matrix, because the matrix skips
  `writer == reader` and was therefore green while the two were merged: **the first
  falsification of this finding failed to go red, and that is what exposed the hole.**
  **Count from the roster, not from a grep.** The decoder list was first derived with
  `grep 'Entity::new("app/state'` over `src/shell/views/` and came up **three short** — it missed
  `content_site` and `games`, which had already promoted their literal to a constant (so the
  literal was not there to find), and `programs`, which writes through another module's codec
  entirely. The census is `grep -rln window_state_path src/shell/views/`: **eleven** window types,
  and the gate asserts `rows.len()` so the next omission fails rather than passes quietly.
  **What this does and does not buy.** It converts *silently adopt another type's fields* into
  *behave as if there were no state* — it does **not** stop the last window to hold an id from
  overwriting the previous holder's state, which is ordinary loss and unchanged. It is
  therefore a correctness floor, not the resume semantics; type-scoping the path
  (`windows/{type}/{ordinal}/state`) is the separate, larger change that would also make
  resume order-independent, and it is a product decision with a migration cost.
  **Why it was worth doing FIRST:** the six remaining AP41 repairs make these reads reliable.
  Repairing a read whose key still collides makes a wrong answer arrive *dependably* — the
  same shape as every defect in this thread, a mechanism working correctly and delivering
  something nobody decided.
  *Process lesson, and it cost the first version of the gate:* **the first assertion was
  written against a derived view and passed while the defect was fully present.**
  `state_snapshot().expanded_paths` reports what is expanded in the *loaded* tree, which in a
  unit test with no entities loaded is empty no matter what was read. **Assert at the adoption
  site, not at a render-derived one** — a rendered assertion is right for a behavioural gate
  (AP31) and can measure nothing at all in a unit test whose fixture never populates the view.
  *Two things the same review turned up in the surrounding data model, neither a defect:*
  (a) the **stated convention is sound and was being applied** — `app_paths.rs` declares
  `app/{app_id}/workspace/…` for per-window state and `app/{app_id}/settings/…` for global
  configuration, which is why `SettingsModel` is not an exception: it holds theme, language
  and the like, is a *stateless typed accessor* over one global entity, and ignores its own
  `window_id`. Two Settings windows showing one configuration is the convention working, not
  a special case. (b) **`window_results_path` has no writer and no reader** — its only uses
  are its definition, its unit test, and the `CloseWindow` removal, so the close path deletes
  a slot nothing creates. Left in place deliberately: ADR-0027 authors published commits fresh
  at the release boundary, so `git log -S` over this history **cannot** establish that no
  earlier build wrote one, and a cleanup for a legacy slot is cheaper than stranding it.
  [AP31, AP39, AP41, D9, `window.rs` `STATE_TYPE` / `next_id`,
  `no_window_state_decoder_adopts_another_window_types_entity`,
  `a_foreign_window_states_expanded_paths_are_not_adopted`,
  `views/programs/mod.rs` `PROGRAMS_VIEW_TYPE`]

- **AP43 — "I wrote it" used as a proxy for "it changed": an IDEMPOTENT WRITE IS NOT AN
  EVENT.** A surface signals its own re-render by persisting something and letting its own
  subscription come back to it. That works right up until the write is byte-identical — and in
  a **content-addressed** store an identical put at the same path is not a change, emits no
  event, and is silently indistinguishable from a write that never happened. Everything the
  surface did that was *not* in that entity is then stranded: computed, held in memory, and
  never drawn.
  **The tell is a surface that displays state it deliberately does not persist.** If what the
  user sees is a pure function of the persisted entity, this cannot bite — no change, nothing
  to redraw. The bug lives exactly where the two diverge.
  *Incident (2026-08-30):* the Shell's scrollback is session-only by design (`to_entity`
  persists `wd`/`history`/`draft`, never scrollback — refresh wipes it, the conventional shell
  behaviour). `ShellWindow::handle_action` returned `dirty = true` for a submission and then
  only called `save_state`, relying on the watch it had installed on its **own**
  `window_state_path`. But `record_submit` skips a consecutive duplicate, so re-running the
  last command changes `history` not at all, clears an already-clear `draft`, and produces the
  identical entity — no event, no rebuild, and the `<pre>` keeps the empty-scrollback
  placeholder while the model holds the rows. **Measured natively on the Direct arm:** first
  command dirties, a different command dirties, the repeat does not, with 7 rows sitting in
  the model.
  **This presented for a day as *"a Shell opened after a reload renders nothing"*, and that
  framing is what made it look undiagnosable.** Warm-vs-cold is not the axis; *did the
  persisted entity change* is. It correlates with a reload because a cold shell's first
  command always grows an empty history, while a returning shell starts with history restored
  — and the natural response to "nothing happened" is to type it again, which is guaranteed to
  be the duplicate case. The earlier hypothesis (*"something re-reads state and wipes the
  scrollback"*) was wrong in the informative way: **nothing wipes anything. The rows are all
  there. The section simply never rebuilds.**
  **Rule: a surface that displays unpersisted state marks its own watch dirty; it may not
  infer a redraw from a write.** The subscription stays for writes made *elsewhere* (an async
  `exec` completing) — it just cannot be the trigger for output the surface produced itself.
  **Do not generalise this into "mark dirty everywhere".** Checked rather than assumed: six
  windows persist in `handle_action` without marking dirty, and the other five are correct
  because everything they render is either persisted (`entity_tree`, `knowledge_base`,
  `chain_trace`, `settings` — display is a pure function of the entity) or arrives on a
  *different* subscription that does see a real change (`query_console` /`execute_console`
  render results out of the event-log prefix, where every entry is a new sequence-numbered
  path). The Shell is the only surface here with a substantial session-only display buffer.
  **Tension worth holding in view, because the same property is load-bearing in both
  directions:** D24 records *"`Unchanged` writes nothing and flips nothing dirty"* as a
  **feature** — on the Apps surface a spurious dirty restarts a running app. That is the same
  no-op-write behaviour that lost the Shell's output. Neither is wrong; the lesson is that
  "nothing changed in the store" and "nothing changed on screen" are different questions, and
  a surface has to answer the second one itself.
  [D9, AP31, AP41, D24, `views/shell/mod.rs` `handle_action`,
  `a_submission_that_changes_no_persisted_state_still_rebuilds`,
  `a_shell_spawned_after_a_reload_still_shows_what_it_prints`]

- **AP44 — Correctness that every future call site has to REMEMBER.** A guard, a hook or a
  bookkeeping step is written as *"and also do X here"* rather than as something the structure
  performs. It is correct the day it lands, because the author had the whole set in their head;
  it decays on the first call site added by someone who did not. The tell is a rule whose
  statement contains the word *every* — *"every mutator bumps the counter"*, *"every factory
  calls hydrate"*, *"every decoder checks the type"* — with nothing that fails when one does
  not.
  **Two instances, one session (2026-08-31), and the honesty about that matters: both came out
  of the same piece of work, so this is a catalog entry and NOT a candidate discipline.** It has
  not yet bitten twice in genuinely different circumstances.
  (a) *Caught by review.* AP41's repair called `spawn_hydrate_durable` from the content-site
  **factory**, so every future window author had to know to add the same line. Moved to
  `WindowView::hydrate_durable`, called once from `WindowManager::spawn` — the class's
  construction path performs it, and `spawn_offers_every_window_the_durable_hydration_step`
  reds if the call is deleted.
  (b) *Caught by a gate, not by review, which is the instructive half.* The Shell's
  "did the user move first" guard was first written as a generation counter bumped in
  `persist`. It read zero in the very test built to exercise it: `handle_submit` changes
  `wd`/`history`/`draft` and does **not** persist (the *window* persists afterwards, from
  `handle_action`), so the command was adopted over anyway. One mutator out of one was already
  missed — before any future author existed to forget.
  **Rule: prefer a witness over a notification.** Where a counter needs every writer to announce
  itself, derive the same fact from the data: the Shell now snapshots
  `ShellState::to_entity().data` — the canonical serialization of exactly the persisted half —
  before the round-trip and compares after. It has no call site to update and covers a field
  added to the persisted half the day it is added. Where a witness is not available, put the
  step on the single construction/dispatch path the members already go through, and gate the
  call site itself (its default being a no-op means nothing else in the suite can see it).
  **The counter-example that keeps this from over-generalising:** AP42's type guard genuinely is
  a per-decoder line, because each decoder owns a different `STATE_TYPE`. What makes that
  survivable is not that authors remember — it is
  `no_window_state_decoder_adopts_another_window_types_entity`, a **matrix that asserts
  `rows.len()`**, so an omitted decoder fails instead of passing quietly. If you cannot make
  it structural, make the census fail.
  **Third instance, 2026-08-31 — and it is the CENSUS that was wrong, which is the failure mode
  to fear most.** `hydrate_durable`'s default is a no-op, so a new window that retains a
  construction read is protected by nothing but its author's knowledge. The answer was
  `tests/window_hydration_census.rs`: every surface that touches `window_state_path` must be
  classified `Hydrates` or `ReReads`, and the table asserts its own length. But its first
  version asked *"does this directory contain `fn hydrate_durable`"* — and when
  `query_console`'s override was deleted **by accident**, the census stayed **green**, because
  `model.rs` carries a `#[cfg(test)] pub async fn hydrate_durable` helper of the same name. A
  gate that was answering *"does this directory mention the function"* in place of *"does this
  window type override the trait method"*. **A census you have not falsified is a census that
  reports what you hoped.** It now scopes the search to the `impl WindowView` block and carries
  its own falsifier as a landed test
  (`the_override_check_does_not_match_a_helper_of_the_same_name`), both directions — because a
  narrowing that matched nothing at all would be vacuous the other way and read as *every*
  surface being broken.
  [AP31, AP39, AP41, AP42, `window.rs` `WindowManager::spawn`,
  `views/shell/model.rs` `hydration_job` (the witness),
  `window_hydration.rs` (the invariants factored, the decision left),
  `spawn_offers_every_window_the_durable_hydration_step`,
  `a_command_run_during_the_read_is_not_clobbered`,
  `tests/window_hydration_census.rs`]

- **AP45 — A test that ASSERTS the non-conformance, under a name that makes it read as a
  decision.** Not AP41's *green by fallback* (the gate's expected value equalled its fallback,
  so it measured nothing) and not the KB gate's *green by depending on the defect* (it had
  encoded a symptom of state loss as its precondition). This is the third face and the worst
  of them, because both of those are silent and this one **speaks**: the suite states the
  wrong behaviour as the requirement, in a sentence, and every reader after that is reading a
  ratified mistake.
  **Measured 2026-09-01.** `GUIDE-ENTITY-WORKBENCH-APP` §5.4 rule 3 has been normative since
  the v0.8.0 public release on **2026-06-21**: an implementation MUST log a violation (WARN
  minimum) on encountering a legacy `source_window` / `source_panel` / `content_type` field in
  a received `app/state/selection`, and *"silent tolerance is NON-CONFORMANT."*
  `Selection::from_entity` dropped all three on a bare `_ => {}` — and
  `from_entity_tolerates_unknown_fields` **constructed an entity carrying `source_window` and
  asserted we ignore it quietly.** Over two months green, and green is not the problem; the
  word *tolerates* is. Nobody re-reads a rule a passing test says they already satisfy.
  **The mechanism, and it is the transferable half: one test name covering two obligations,
  where we met one of them.** V7 §2.6 open-types genuinely does require unknown fields to be
  skipped **silently**, and that is what the test was written for and what it correctly
  proved. §5.4 rule 3 carves three *named* spellings out of exactly that set and requires the
  opposite. A single test spanning both could only assert one, and it asserted the one we had
  already done. **When a rule carves an exception out of a rule you satisfy, the exception
  needs its own test, or the general case will stand in for it and pass.**
  **The second-order cause: we were conformant on emit and read only the emit half.** §5.4 is
  five numbered rules — two emit-side, one read-side, one round-trip, one deferred. Our
  emitter was clean, so the section read as *done*. **A normative section is not satisfied by
  the arm your code happens to sit on** — enumerate the rules and say which line answers each,
  which is the only reason rules 1, 3 and 4 now each have a test naming its own number.
  **And the trap sitting next to it, which is why the gate is scoped to the entity type and
  not the field name:** `content_type` is *retired* on `app/state/selection` and **required**
  on `app/state/window-index` (§4.2a says so by hand). A read-side gate written on the field
  spelling would fire on our own ruled index schema. The same string, two slots, opposite
  obligations — check what a field name means *on the slot you are on*.
  [AP31, AP39, AP40, AP44, D12, `selection.rs` `legacy_field_violation` /
  `Selection::decode` (violations returned, not only logged, so the *wiring* is testable
  without a subscriber), `from_entity_skips_genuinely_unknown_fields_silently`,
  `from_entity_reports_every_retired_field_rather_than_tolerating_it`,
  `an_unlisted_source_field_is_still_reported_under_rule_one`,
  `the_legacy_gate_is_scoped_to_the_selection_type_not_to_the_field_name`,
  `a_legacy_field_is_not_re_emitted_on_the_round_trip`]

- **AP46 — The fallback surface is taken down on "the replacement STARTED", not "the
  replacement is LIVE" — so it disappears exactly when it becomes necessary.**
  **Measured 2026-09-01.** `start()` hid `#loading` immediately after setting the DOM-mode
  class — *before* peer construction and before `boot_load`'s ~14 awaits. The signal it acted
  on was *WASM is running*; the signal it needed was *the app can render*. Those differ by the
  entire application-tier boot: a bounded worst case of tens of seconds (one 3 s
  deployment-document deadline plus four 5 s origin writes), with no frame loop and no
  watchdog behind any of it, because both install after `boot_load` returns.
  **Three facts stacked to make the gap total rather than a worst case**, and the third is
  what turns this from untidy into the catalog: (1) the hide ran first; (2) the one early-paint
  path that could have covered it, `boot_fast_paint`, is `DISABLED_FOR_CONSOLIDATION` and so
  paints nothing on any deployment; (3) the always-visible *"Stuck here? Open System
  Recovery →"* hatch lives **inside that same div**, so the escape hatch built for precisely
  this failure was removed at the moment it started to matter. A bounded 3 s stall and a
  permanent brick rendered identically, and neither offered a way out.
  **The transferable half: tear a fallback down on the signal that the replacement is LIVE,
  never on the signal that it has STARTED — and prefer a signal with ONE call site.**
  `boot_progress::armed()` is called from one place, after the first `requestAnimationFrame`
  is scheduled. The correct behaviour on a boot that dies earlier then comes *free from the
  placement* rather than from a handler somebody has to remember (AP44): the surface stays up,
  carrying the recovery link. The pre-fix code had the exact inverse — a boot that died left a
  blank page indistinguishable from a finished one.
  **Second-order cause, and it is the reusable one: bounding a wait and rendering something
  during it are different obligations.** The boot audit measured the bound and wrote the
  sentence — *"bounded is not the same as observable"* (`AUDIT-BOOT-PATH-2026-08-27.md` §2) —
  and then the three sessions of work that followed treated only the bound, because D23 has an
  enforcement point and the other half had none. **A phrase in an audit is not an enforcement
  point.** Note also what this does NOT close: an application-tier step can still prevent the
  window manager. That is B-1's two-phase boot, and it is blocked on a substrate constraint the
  audit's §4 does not name — `boot_load` holds `&mut EntityApp` across every await while the
  rAF closure `try_borrow_mut()`s the same cell each frame, so spawning it behind the loop
  reproduces the blank page with a `FRAME SKIP` line under it. (**The remedy first written
  here — "make `Peers` shareable" — was overstated and is withdrawn**: `DispatchHandle` is
  already cloneable, arm-agnostic and transport-owning, and is the blessed shape. See
  `AUDIT-BOOT-PATH-2026-08-27.md` §4a.) **Observability and non-fatality are separable, and
  only the first was cheap.**
  [D13, AP3, AP36, AP44, `boot_progress.rs` (`armed`, one call site after the rAF arm;
  `step`, best-effort by design and said so), `index.html` boot stall reporter,
  `a_stalled_boot_shows_the_boot_surface_instead_of_a_blank_page` — falsified in both
  directions: restoring the early hide reds it with the production symptom, neutering `armed`
  reds it with the surface left covering the app]

- **AP47 — A wait that returns its LAST OBSERVATION when the budget runs out is not an
  assertion, and `?` on it reads exactly like one.** **Measured 2026-09-01.** `poll_json`
  (`tests/e2e_worker.rs`) returns `Ok(value)` on timeout — deliberately, because most callers
  poll and *then* assert on what came back, and that is the correct shape. The failure is the
  other shape: `poll_json(..).await.map_err(|e| "the console never offered X")?`, which is how
  three checks in a new gate were written. The `?` can only fire on a **WebDriver transport
  error**; the timeout it was written for returns `Ok` and sails straight through, so the
  message names a condition the code cannot detect.
  **What makes this catalog-worthy rather than a typo: it was found by a neuter that PASSED.**
  The gate was falsified five ways; the neuter for the confirmation step came back green, and
  the first explanation to hand — a mis-anchored `str.replace` that hit an inner call site with
  the same text — was *also* true. Two independent defects behind one green, and fixing only
  the visible one would have left a gate that could never see the thing it was written for.
  **A neuter that passes has two possible causes and you owe both:** the gate does not measure
  it, or the neuter did not land. Check the served bytes before concluding either.
  **The rule: after a bounded wait, assert on the value it returned.** Say what you saw, not
  what you were waiting for. And note the shape it shares with AP45 and AP37 — a mechanism
  documented in prose (here, an error message) that no compiler maintains, on a path where the
  documentation is the only thing anyone reads.
  [D10, AP37, AP45, `poll_json` (returns `Ok(last)` by design — the caller asserts),
  `the_recovery_console_resets_the_program_and_keeps_the_tree` (six neuters, six distinct
  reds, all observed after the fix)]

- **AP48 — An exhaustively-tested model says nothing about the surface that consumes it, and the
  consumer is where a preserved distinction gets thrown away.** **Measured 2026-09-01.**
  `doctor.rs` shipped with 33 passing native tests, including ones asserting that its five
  verdicts have five distinct words, that only one counts as clear, and that an unreachable
  source can never report as healthy. Two defects survived all of it, and **neither was
  reachable from any test of the model**:
  (a) the section was appended **below a platform early-return** in
  `dom::system_overview::render`, so it existed in the Tauri desktop build and **not in a
  browser** — where both of the incidents it answers actually happened, one of them on a phone.
  (b) the renderer filtered findings on `!verdict.is_clear()`, which is four of the five states,
  so *"nothing to compare"* and *"not checked yet"* were listed as findings and an ordinary
  healthy profile rendered **three paragraphs of non-problems under a heading that says
  Problems** — the screen people learn to close, which costs exactly the attention the real
  finding will need.
  **(b) is the transferable half: AP40 has to hold at the CONSUMER, not only at the decision.**
  The model split the outcomes correctly and the last hop collapsed them back into a boolean.
  Enumerating states buys nothing if the surface re-merges them, and no test of the enum can see
  it happen — the collapse lives in the caller.
  **The structural fix is to put the predicate beside the states, not in the renderer.**
  `Verdict::warrants_attention` is now a method on the model with its reasoning attached, so no
  renderer has to remember which verdicts count as a problem (AP44's shape), and it is gated in
  both directions: a healthy profile shows zero rows, and a real divergence is still put in
  front of the user. A one-way test would have passed the silent version.
  **And the honest note about how both were found: by running the app.** Not by review, not by a
  gate. A surface's *placement* and its *noise level* are correctness properties, and this repo
  had no gate that could observe either.
  **That hole is closed for this surface as of 2026-09-02** —
  `the_problems_card_is_in_the_browser_and_quiet_until_something_is_actually_wrong` asserts both,
  by **text** (there is no class to select on, and adding one would measure the hook), and both
  neuters red: moving the section below the `!output.tauri` return, and restoring the
  `!is_clear()` filter, which reds printing the three non-problems by name. It runs on the
  **black-hole rig**, because the state that makes the surface speak — `DocumentRead::Unheard` —
  needs an origin that accepts and never answers, and because D23's deadline is what makes the
  *Checking…* window observable rather than a race. **Closed for this surface, not for the
  class:** every other window's placement and noise level are still unmeasured, and the lesson
  above is what says whether that matters for one you are about to add.
  [AP40, AP44, D13, `doctor::Verdict::warrants_attention`,
  `nothing_to_compare_is_not_a_problem_and_a_divergence_always_is`,
  `a_real_divergence_is_always_put_in_front_of_the_user`,
  `dom/system_overview.rs` (the `!output.tauri` return, with the reason at the call site)]

- **AP49 — A heuristic on the VALUE standing in for provenance, on a field that gets refreshed
  from a remote source.** **PROMOTED to D25 on 2026-09-02**, in the change that landed both
  enforcement points. The entry stays as the **incident record** — the two shapes and what each
  cost — because the discipline states the rule and not the evidence; **D25 is the rule.**
  *(a)* Site origins, B1: `put_if_absent` used to mean *"the user overrode this"*, so an
  override was silently ignored. *(b)* `home_site`, 2026-09-02, found by a consolidation audit
  with no failing symptom: `home_is_local = !never_established && (peer.is_empty() || peer ==
  system_pid)` used to mean *"the user set this"*, which reads the user's deliberate choice as
  *"a deliberate choice of something **local**"*. A reader who picked a **cached foreign** site
  in the boot-target picker — which offers them, labelled `"{site} (cached)"` — lost it on the
  next boot **and** acquired a durable `peer_supersession` record naming their own chosen peer
  as *retired*, which `resolve()` then applied to every stored reference to it. The home
  reverting is E1; the supersession is not — it has no user-facing removal path, and
  revalidation *keeps* it, because the domain does not contradict it.
  **Three things worth carrying, none of which is "add a mark".**
  **(1) The guard was reasoned out correctly and implemented one step short.** Its own comment
  says *"routing may be adopted and preferences may not"* — the invariant is right there, and
  the code below it tests the value instead of the intent. A comment stating the right rule is
  not evidence the code implements it.
  **(2) The defect was unreachable on a dev profile**, where the domain declares nothing and the
  whole block is skipped — so *"it works here"* covered the entire space in which it cannot fail.
  **(3) The gate-first order is what turned a five-link code read into a measurement.** F1 was
  written up as *confirmed by reading, unrun*; the browser gate reproduced it before any fix and
  the log carried both halves, which is why the audit struck its own "cannot say without
  instrumentation" line rather than deleting it.
  [D25, AP30, AP40, `MODEL-STAKEHOLDERS-AND-OWNERSHIP` §2.2, `session_config::decide_home`,
  `every_deployment_declared_field_says_who_owns_it`,
  `a_home_the_user_chose_is_not_overwritten_by_the_deployments_declaration`,
  `AUDIT-HEAL-PATH-AND-THE-OWNERSHIP-GAP-2026-09-01.md`]

- **AP50 — A census with one column reports on the column it has: the field said who OWNED it
  and never said whether anybody RE-READS it.** 2026-09-03, found reviewing re-key recovery at
  release closeout, no failing symptom. `every_deployment_declared_field_says_who_owns_it` was
  built as D25's enforcement point and is a good census — falsified, count-asserted, every row
  naming its mechanism. It asks *whose value wins on the next boot*. It does not ask *does the
  deployer's value ever arrive*, and **the two fields that answered the first question best were
  exactly the two whose refresh was broken**: `name_registry_pin` (provenance via `PinSource`,
  and adopted only inside `HomeDecision::AdoptDeclared` — so a deployment that added or moved its
  registry pin reached a returning profile only if the *home peer* changed in the same publish,
  an unrelated trigger) and `name_resolver_max_ttl_ms` (deployer-only, and refreshed on **no**
  warm boot at all — only by `apply_to` on a cold one).
  **This is AP36's third instance** — the guard on the acquisition rather than the decision — and
  R1's own comment, ten lines above the defect, states the rule it breaks: *"the guard moves off
  the FETCH and onto the ADOPTION, which is where it always belonged."*
  **And it was not forgotten — it was DEFERRED, in writing, and the deferral outlived its
  reader.** `DESIGN-RESILIENCE…` §1.1b's *"What it does NOT cover"* says it plainly: *"Divergence
  in anything but identity. If the peer is unchanged, nothing is adopted… widening it silently
  would have been scope creep."* That was a defensible call at the time. What made it a defect is
  that the deferral lived **only** in a design doc's exclusion list, while the instrument built
  two weeks later to enforce exactly this class — the ownership census — did not encode it, and a
  census that is green is read as coverage. **A known gap recorded in prose and absent from the
  gate that was later built for its class is indistinguishable from a closed one.** Same shape as
  `make lint` not compiling the e2e suite while `AGENTS.md` recorded the `make test` half of that
  hole: *recording a gap is what makes it look handled.*
  **Three things worth carrying.**
  **(1) The direction of the miss is what makes it hard to see.** Every other bug in this arc is
  *the client acted on something stale*; this one is *the client never learned something true*.
  There is no wrong value on screen and no failing request — a correct publish simply does not
  arrive, indefinitely, and the profile that has never booted is fine while the returning one is
  not. That is the `origins` CDN-move bug exactly, once per field that was left out.
  **(2) The worse of the two to leave stale is the one with no user-facing surface.**
  `name_resolver_max_ttl_ms` is the §6a ceiling that protects the *consumer against the registry*
  — a deployer tightening it is doing security work that reached nobody who had already visited.
  A field being invisible is a reason to gate it harder, not a reason it matters less.
  **(3) The fix is a column, not a patch.** `Refreshed::{EveryWarmBoot, FirstContactOnly}` is now
  the census's second axis, each row naming its mechanism or its reason, with the routing set
  asserted — so a field added tomorrow has to answer *both* questions. Patching the two fields
  and leaving one column would have made the third instance identical to the first two.
  [AP36, AP40, AP44, D25, `session_config::decide_routing_refresh`,
  `every_deployment_declared_field_says_who_owns_it`,
  `a_changed_routing_knob_is_adopted_regardless_of_what_the_home_did`,
  `a_users_registry_pin_still_wins_after_the_seed_refreshes`]

- **AP51 — A survey of a tool's OUTPUT cannot tell *"nobody asked for this"* from *"the tool
  cannot express this"*, and the uniformity that reassures you is the defect's own fingerprint.**
  2026-09-03, caught by the operator, not by me. Asked what multi-peer-at-one-domain costs the
  re-key design, I surveyed every `/entity-deployment.json` on hand — both live domains, four
  local `dist-*` trees — found **exactly one origin in each**, and wrote *"measured exposure:
  zero; design work, not a live defect."* Every one of those documents had a single origin
  **because `emit_deployment_config` built a fresh single-entry map and `fs::write`-clobbered the
  file**. The sample was unanimous because the emitter had no other behaviour. Publishing two
  peers to one out-dir — four minutes — showed the second publish erasing the first peer's origin,
  moving `home_site` by publish order, and thereby writing a **false supersession record** against
  a peer that was alive and serving.
  **Three things worth carrying.**
  **(1) The word "measured" was doing false work.** The measurement was real and the *inference*
  was the error: artifact uniformity was treated as evidence about demand when it was evidence
  about the producer. **Name what your sample is a sample OF.** Six documents were a sample of one
  emitter, not of six deployment intentions.
  **(2) The capability was documented as working the whole time** — `--prefix` is *"the per-peer
  hosting scope"*, `DESIGN-DEPLOYMENT-GENERATIONS` §7 says the document *"names peers, their
  prefixes, their active generations"* and even calls multi-peer *"built and unexercised"*. **Read
  the tool against its spec, not against its output**; the spec said what it should do and the
  output could not have revealed that it didn't.
  **(3) It is AP34/AP35 moved off the test population and onto the artifact corpus.** *Green
  because the failing configuration was not in the population* has a twin: *reassured because the
  corpus was produced by the thing under assessment.* Ask who generated your evidence.
  [AP34, AP35, AP44, `home_claim`, `two_peers_on_one_domain_both_survive_in_the_document`,
  `DESIGN-RESILIENCE…` §1.1g, `DESIGN-DEPLOYMENT-GENERATIONS` §7]

- **AP52 — An operation scoped to the CONTAINER of a shared resource, in a layout that is scoped
  per-owner one level down.** 2026-09-03. `publish`'s clean deleted `{base}/sites` and
  `{base}/content` — the *hosting scope* — while the layout is peer-scoped at `sites/{peer}/…` and
  `content/` is a **shared, content-addressed store**. Publishing a second peer at one origin
  therefore deleted the first one's signature blob and its whole projection; `publish --verify` on
  the first: *"1 BROKEN entry — this tree is not safe to serve"*, *"a pinned consumer resolves
  NOTHING from this tree."* The peer's own tree directory survived, which is what made it quiet —
  a successful publish and a directory that still looks right.
  **Three things worth carrying.**
  **(1) The comment named the case it handled and read as if it handled the other.** It said the
  clean is *"scoped to this prefix so a sibling peer's tree survives"* — true of a sibling at
  **another** prefix, silent about a sibling at the **same** one, which is the topology the guide
  has described from the start. *Check which sibling a scoping claim protects.*
  **(2) Content-addressing makes writing safe and says nothing about deleting.** A hash is a
  self-certifying name, so two peers writing the same blob cannot hurt each other — which is
  precisely why the store is shared, and precisely why a per-publish `rm -rf` of it is wrong. The
  correct shape is an origin-wide keep-set (design §7), and until it exists **not deleting is the
  right default: accumulating bytes is recoverable, deleting another publisher's signature is
  not.**
  **(3) A file count could not have seen it.** Both peers published the same site set, so the blob
  count was identical before and after. The gate asserts through `publish --verify` — the repo's
  own consumer-shaped walker — because the property is *is this still serveable*, not *are there
  still files*. **Before reasoning about whether an artifact survived, check whether the repo
  already ships a walker that answers it.**
  [AP44, AP51, `a_second_publisher_at_one_origin_does_not_break_the_first`,
  `AUDIT-MULTI-PEER-HOSTING-AND-THE-HOME-SITE-2026-09-03.md` F1,
  `DESIGN-DEPLOYMENT-GENERATIONS` §7]

- **AP53 — A discovery artifact that is SHARED by path and PER-OWNER by content, followed without
  checking whose it is.** 2026-09-03, and it was filed as cosmetic first — the correction is the
  entry. `transport-profile` lives at `{base}/transport-profile`, one per hosting scope, and its
  contents describe one peer (`tree_url_prefix = {origin}/{peer_id}`). `DirFetcher::manifest_path`
  resolves *"in order of authority: what the publisher advertised, then our own convention"* — so
  at an origin serving two publishers, reading peer **A** followed peer **B's** advertised layout
  and looked for A's manifest where B's lives. Verdict: *"the signed root is not walkable — a
  pinned consumer resolves NOTHING from this tree"* — **against a tree that was completely
  intact.**
  **The transferable half is how it was found: it was filed as bounded/cosmetic and a gate written
  for a DIFFERENT finding failed on it.** Two independent defects wearing one symptom. A severity
  judgement made from reading ("bindings reference the profile by hash, so the standalone artifact
  is only a convenience") was wrong because it enumerated the *documented* consumers and missed the
  one in our own reader. **When you downgrade a finding to cosmetic, name the consumers you checked
  — and grep for the ones you did not.**
  **The fix is a rule, not a special case: an advertised layout that DECLARES a different peer is
  not authority for this one.** And the arm that matters is the default: **absence is trusted**,
  because a conformant publisher need not emit `peer_id` and absence is not evidence of a
  *different* peer — only a positive mismatch disqualifies. Rejecting on absence would have broken
  reading core-go, a live cross-impl path. Same shape as `peer_supersession::revalidate`'s *absence
  of evidence is never evidence*, one layer out.
  [AP40, AP52, `PublishLayout::profile_peer_id`,
  `a_profile_names_the_peer_it_is_about_and_silence_is_not_a_mismatch`,
  `AUDIT-MULTI-PEER-HOSTING-AND-THE-HOME-SITE-2026-09-03.md` F3]
- **AP57 — Visibility decided by the app, beside a kernel that owns it: a second permission system
  built out of types, namespaces and prefixes.** (AP54–AP56 are recorded in `AGENTS.md`; this number
  follows them.) With grants debug-open, a file an app handed over was listed to peers; the fix moved
  it to a prefix peers do not list, and the rule was written down as *"ask who can LIST a path"*.
  Every later file feature inherited it: `app/entity-browser/{user-file, app-file, file-offer}` are
  **one body under three tags**, `system/content` got three namespaces the code itself calls *"not an
  access boundary"*, **Offer to peers re-ingests the bytes and writes a second manifest**, and
  `kept_files::TakeBack` revokes by moving entities between prefixes. Each diff was locally right
  (*don't show a private file to peers*) and none asked who owns visibility — **AP12's tell verbatim,
  in the permission domain instead of connection state**, which makes this AP12's second shape and a
  **promotion candidate** (*the browser does not decide who may read; grants do*), not yet a
  discipline: it has no enforcement point. Candidate per-diff question: *does this diff decide who may
  read something — and is that decision a grant?* The kernel already expresses the replacement
  (`PathScope { include, exclude }`; `system/capability:configure` via `share::author_policy`); what it
  lacks is namespace-scoped `system/content:get` (CONTENT §6.4.2, routed K-4), without which no grant
  keeps bytes private. [AP12, D1, `AUDIT-2026-09-14-d-MY-FILES-IS-IN-THE-TREE-AND-ITS-PRIVACY-IS-A-SECOND-PERMISSION-SYSTEM.md`]
- **AP58 — A measurement pinned to the COUNTERPART'S APP and not to its kernel: half a posture,
  printing as a whole one.** (2026-10-02.) `make crossimpl-wb-feed-live` dials an
  `entity-workbench-go` peer and reads its feed. Its first build-posture line named *their* ref —
  `workbench-go 1f0879b` — and that is **half** the pair: their app links `entity-core-go` by path
  with **no cross-repo lockfile**, which is precisely how we link `entity-core-rust`. **Measured: two
  runs 44 minutes apart, both named refs unchanged, our side unchanged — one green with three entries
  read, one refused at `hello`.** Another seat had edited (and then committed) core-go in between.
  Without a pin the gate reports a **wire-conformance break as a feed defect**, which is the most
  expensive misattribution this rig can make: it points at the feature under test instead of at the
  two kernels.
  **This is `make build-pair`'s lesson arriving from the other direction, which makes it a second
  instance in a different shape.** The first was ours and inward-facing — a clean, repeatable A/B
  whose arms differed by kernel-at-build-time rather than by our code (2026-10-01) — and it produced
  `CORE_RUST_REF` plus the instruction to bracket a campaign with `make build-pair`. The second is
  outward-facing and about somebody else's tree, and nothing in the first fix covered it, because
  every instrument we had was pointed at our own pair.
  ⇒ **Promotion candidate** (*a cross-seat measurement names BOTH pairs or it is an anecdote*), with
  an enforcement point already in place rather than promised: `XI_CORE_GO_REF` `git archive`s both
  their trees at a ref into our `target/` and rewrites the kernel path with a `go work edit -replace`
  in **our** copy, the gate prints both pairs in its own output, and an unpinned run says so in the
  line a reader will quote. Candidate per-diff question: *does this diff measure another seat — and
  does the result name every commit it depended on, theirs included?*
  [AP44, `tools/e2e/crossimpl-live/go_author.sh` `resolve_sources`,
  `ROUTING-2026-10-02-a-entity-core-rust-…-omits-the-member.md`,
  `docs/agents/memory/cross-impl-and-vocabulary.md`]
- **AP59 — A cohort uniformly permissive about a required member cannot see it missing, and every
  seat's own suite is green.** (2026-10-02.) `hello.timestamp` is required by
  `ENTITY-CORE-PROTOCOL` §3.8 / §4.7 step 4 (unit `0.8.3.22`). `entity-core-rust` **omits it at all
  six hello construction sites and does not enforce its absence either**, so rust↔rust handshakes
  perfectly and no gate in this repo, in the kernel, or in the conformance suite reds. `entity-core-go`
  implemented the unit and now refuses **every** core-rust hello with `400 invalid_request`; `py`
  emits it. **The defect was discoverable only by a live dial from a second implementation**, and the
  thing that found it was a feed gate — a gate about an application-tier vocabulary, two layers up.
  **This is the ADR-0012 overclaim warning with a measured instance behind it:** *cohort-consistent is
  not independent convergence*, and a suite each seat runs against its own vectors is blind to a
  member nobody emits. The structural lesson is not *"check timestamps"* — it is that **symmetric
  leniency is invisible from inside the cohort**, so the instrument for it is a live cross-impl path
  and not another test. [D8, D12, AP58, `ROUTING-2026-10-02-a-…`, `K-9` on
  `docs/status/TRACKER-entity-core-rust.md`]
- **AP60 — A rig's premise expires, and the red lands on the product with a plausible story already
  attached.** (2026-10-14, `B-28`; owned by **D26**.) `emit_registry_walk_fixture` pinned
  `--issued-at=1789000000000` (2026-09-10) so its cuts would be byte-identical. `DEFAULT_TTL_MS` is
  30 days and `peer_issued::resolve_one` checks the **real** clock, so on **2026-10-10** the rig
  began emitting an **already-expired** binding. The resolver refused the name — correctly — the
  publication probe therefore **never ran**, and the gate reported *"the probe did not license a
  Feed open for a publisher who publishes one."* **Every layer behaved correctly and the gate's own
  message described a product defect.** The row opened against it named a `seq` floor and a
  58-commit kernel bump as suspects, and a session's budget went to both.
  **Three things made it expensive, and they are the generalisable part:**
  (i) **the fuse was invisible** — a pinned constant is the most innocuous-looking line in a
  fixture, and the expiry it implies is written nowhere;
  (ii) **the failure surfaced three steps from its cause**, because a failed resolve leaves the
  publish phase `Idle` and `Idle`/`Running`/`Failed`/`Done(vec![])` **all draw zero rows** — four
  states collapsing into one DOM observation, so `probe=[]` could not name any of them; and
  (iii) **the kernel had just moved 58 commits**, which supplied a story that fit. *When an
  instrument can only be wrong in one direction, a plausible cause arriving at the same moment is
  not corroboration.*
  ⇒ the cause was found by **tracing the value one level up the chain it was drawn on** (A1), not by
  testing either hypothesis: `Publishes::word()` onto the row, then `Phase::word()` onto the card,
  and the answer was `resolve_error: "binding expired at 1791592000000"` — already on screen the
  whole time, as prose nothing could assert on.
  **Second instance in a different shape, which is what promoted D26:** the same bug sat in
  `tests/fixtures/registry-federation` pinned at 2025-08-24, expired 2025-09-23, and was found **a
  year later by another seat** (`entity-workbench-go`'s `B-15`). Its fix was a comment and a README
  line; the e2e rig was authored *after* it and by a session with no reason to read either.
  [D26, AP40, `B-28`/`B-31`/`B-32`, `docs/agents/memory/testing-and-the-gates.md`,
  `Makefile` `FED_VECTORS_ISSUED_AT`]

- **AP61 — A behavioural rule written inside a `cfg`-gated module, where the native suite cannot
  reach it.** (2026-10-29, `desks::should_arrange`.) *When is a desk re-laid?* shipped as three
  booleans at their call site in `src/shell/dom/mod.rs`. Each was a deliberate decision about behaviour a
  person had complained about; none was reachable by `make test`, because `crate::dom` is
  `#[cfg(target_arch = "wasm32")]` — **a test that referenced it would compile to nothing and report
  green without ever running.** ⇒ **Extract the decision into a pure function and leave the gated
  module the job of reading state and calling it.** A three-line move bought six native tests and
  six falsifications.
  ⚠ **This is the THIRD shape of one trap in this repo**, which is why it is catalogued rather than
  left as a note: (i) a gate referencing `DOM_STYLES` compiles away, so the breakpoint gate reads
  the stylesheet with `include_str!` instead; (ii) `make test` compiles `tests/e2e_worker.rs` to
  nothing under `#![cfg(feature = "e2e")]`, so a green suite is no evidence that file parses; (iii)
  this. **The common tell: the thing you want to assert about is behind a `cfg` the test binary does
  not satisfy, and the compiler is happy either way.** Cheap check — if a rule is a boolean
  expression whose operands are all already-computed values, it does not touch the platform and does
  not belong behind the gate.
  [D12, AP18, `window_order`, `REFERENCE-WINDOW-PLACEMENT.md` §7]

- **AP62 — N surfaces answering one question independently: the DISAGREEMENT is the defect, and
  picking a winner between them is not the fix.** (2026-10-29, `window_order`; the operator's
  *"the location and the view is actually not matching"*.) Six surfaces listed the same windows —
  the scrolling column, the scrolling row, the taskbar, the palette's *Open Windows* group, an
  arrangement's tiles, and the automatic fill's queue. Two of them were newest-first and four were
  spawn order, **both deliberately**, so every candidate fix took the shape *"make surface A agree
  with surface B"* and every one of them would have left a third surface out. ⇒ **One stored value,
  one pure function, one caller per frame handing the result to all of them.** The class of bug is
  then gone whichever value is stored, because one function with one caller cannot disagree with
  itself — and the choice between two defensible answers becomes a preference rather than a
  decision somebody has to defend.
  ⚠ **The diagnostic smell is "two of them already agree."** That reads like two votes for an
  answer; it is a hint that the thing being decided is not *which* answer but *how many deciders*
  there are. Count the surfaces before choosing. ⚠ And beware the implementation that re-sequences
  by moving DOM nodes — see `GOTCHAS.md`'s windows section, where a reparented `<iframe>` reloads.
  [D12, AP56, `B-41`, `REFERENCE-WINDOW-PLACEMENT.md` §2.1]

- **AP63 — A durable record written, read, and acted on for everything EXCEPT the obvious thing.**
  (2026-10-29, `window_index` / `B-46`.) The window index recorded `(id, type_name, peer_id)` for
  every open window, on every change, and boot decoded it — to install claims, raise an id floor and
  authorize a sweep. **Putting the windows back was not on the list**, so a reload came back to an
  empty surface while a correct and complete record of what had been open sat in the tree. The
  operator reported it as data loss (*"apparently we just throw it away"*); nothing was being thrown
  away, and the missing piece was a **read**, not a write.
  ⚠ **The tell is that the module's own header is a list of what it is FOR, and the list is
  complete and correct.** `window_index.rs` opens with *"It buys three things"* and buys exactly
  those three. Nothing in the file is wrong. The gap is only visible from outside, by asking what a
  person expected the record to do — which is why *"we store it"* and *"we use it"* are different
  claims and a review that checks the first passes.
  ⚠⚠ **And the neighbouring gate can be exactly right and still not the one you need.**
  `each_window_returns_to_its_own_slot_whatever_order_they_reopen_in` is green, was green throughout,
  and is a true invariant — about **re-opening**, which only a user did. **Read your gate names as
  claims about who acts.** A suite full of green assertions about user-initiated flows says nothing
  about what boot does on its own.
  ⇒ **For any durable record, write down what reads it, and check that list against what somebody
  would assume it enables.** When those differ, the difference is either a feature or a documented
  scope line — never silence.
  [D12, D7, AP30, AP42, `B-46`, `AUDIT-2026-10-29-b` §4]

- **AP64 — A feature that MASKS a defect under a condition nobody would report, so the defect is
  filed as intermittent and never reproduced.** (2026-10-29, the window restore vs `B-47`.) Five
  preferences read their defaults on every Worker boot because nothing subscribed their prefix. The
  window restore re-opens the previous session's windows — and if **Settings** happened to be among
  them, that window's own watch primed the cache mirror and the preferences then read correctly.
  So the bug's trigger was *"was Settings open when you last closed the tab"*: invisible to the
  person, absent from any report, and a reproduction that fails half the time.
  ⚠ **It was found because a falsification came back GREEN.** Deleting the fix left the gate
  passing — and the standing rule (*when a falsification comes back green, the first hypothesis is
  that the falsification missed*) is what turned a false all-clear into the finding. The gate had
  left Settings open across the reload, so it was measuring the mask.
  ⇒ **A gate for mechanism X must deny itself every other route to X's effect**, and say which ones
  at the assertion. Here: close every window before the reload, and assert the surface is empty
  *before* asserting the preference held.
  ⚠ Second-order, and the reason this is its own entry rather than a note on AP61: **two features
  that are each correct can combine into an observability failure.** Neither the restore nor the
  subscription is wrong; the pair is what made a deterministic bug look stochastic.
  [AP30, AP60, `B-46`, `B-47`, `method-how-we-measure`, `AUDIT-2026-10-29-b` §6a]

- **AP65 — Landing a boot-time behaviour invalidates the PREMISE of every gate that described the
  old boot, and they red while being right.** (2026-10-29, `B-46` reddening four scenarios.) Four
  e2e scenarios took the shape *"reload, then open window X first"* — a complete description of the
  browser while a reload came back empty. Once boot re-opened the previous session's windows, the
  click landed beside a restored window of that type, multi-instance is the default, so it spawned a
  **second blank** one — and each gate then read the duplicate's state and reported the exact defect
  it had been written to catch. **Four convincing reds, zero product defects.**
  ⇒ **Before believing a red that arrived with a boot-path change, ask what the gate assumed boot
  did.** The repair is a scope line in the gate (*this scenario is about what the USER does, so turn
  the boot behaviour off*), not a loosened assertion — a gate that exercises two mechanisms names
  neither.
  ⚠ **Measure the baseline rather than reasoning about it.** Of five reds in that filter, four were
  premise and one was pre-existing; the way that was established was stashing the session's work,
  rebuilding at `HEAD` and re-running — where the fifth was red too, and red at a *different* point,
  which is its filed bimodality (`B-29`) showing two faces.
  [AP60, AP61, `B-46`, `B-29`, `testing-and-the-gates`]

- **AP66 — A completeness check keyed to a HAND LIST proves only that the two lists agree with each
  other.** `src/adapters/connectivity/connections.rs` carried the gate for D27's class over an `include_str!` roster of six
  view modules, *and* a second test — `the_connections_reader_roster_is_complete` — whose entire job
  was to stop the roster going stale. It did it by comparing the roster against a **second**
  hand-maintained list of the same modules. Both passed, for months, and the whole arrangement reads
  as belt-and-braces: a gate, plus a gate on the gate.
  ⇒ **A reader in neither list is invisible to both.** Measured 2026-10-29 by walking `src/shell/views/`:
  **eight** modules read that registry, not six. `shell` and `access_log` were in neither, and
  `shell`'s read was a real uncovered defect — `PeersBinding::connected_peers`, which its own doc
  comment calls *"the source of truth for currently connected remotes."*
  ⚠⚠ **The roster's stated argument for staying hand-made was backwards, and it is persuasive enough
  that the next person will reach for it:** *"walking `src/shell/views/` at test time would silently cover a
  new module with no decision taken."* The opposite is true. Under a walk, a new reader that does not
  subscribe **fails the gate**, and the author is forced to decide; under a list, it ships and the
  author is never asked. ⇒ **A check over an enumeration must derive the enumeration from the
  artifact it is checking** — `std::fs::read_dir` over the source tree, the way
  `window_hydration_census.rs` already did one file over, having earned it the same way (*"a literal
  grep for the type string missed three surfaces the last time this was counted by hand"*).
  ⚠ And the tell is specific: **if the completeness check's inputs are the same KIND of thing as the
  roster, it is not a completeness check.** It is a consistency check between two copies.
  [AP29, AP42, D27, `B-48`, `tests/worker_read_coverage_census.rs`, `method-how-we-measure`]

- **AP67 — An `async fn` wrapper moves the instrument's "before" reading to AFTER the thing it was
  measuring, so the gate passes on the defect it exists to catch.** Eight window models carry a
  `#[cfg(test)] pub async fn hydrate_durable(&self, …)` convenience wrapper. A test for the
  `Superseded` outcome written through it reads perfectly:
  `let job = model.hydrate_durable(&peers); provoke_the_race(); assert_eq!(job.await, Superseded)`.
  **It is vacuous.** An `async fn` body runs *nothing* until the first `.await`, so
  `durable_hydration_job` — and with it the capture of the `before` witness — happens after
  `provoke_the_race()`, not before. The witness sees the post-race state on both reads and reports
  agreement.
  ⇒ Measured 2026-10-29 (B-50): a Files-window gate of exactly that shape **survived its own
  falsification** — the computed place was put back inside the persisted form, which is precisely the
  defect, and the test stayed green. Repaired by building the job first
  (`hydration_job(&peers)`, which captures the witness on the spot) and awaiting it after. The
  shared gate in `window_hydration.rs` was correct all along for a reason nobody had written down:
  its helper returns the *job*, not a future over the job's construction.
  ⚠ **Generalize past `async`:** any instrument whose baseline is captured lazily measures from
  wherever it was first polled. ⇒ **When a gate's verdict depends on WHEN a baseline was taken, take
  it in the test body and assert you have it** — do not route it through a convenience wrapper, and
  do not trust a green falsification of a timing gate until you have seen it red.
  [AP31, AP44, D27, `B-50`, `src/shell/windowing/window_hydration.rs`, `method-how-we-measure`]

- **AP68 — The SCOPE of a search is part of the claim, and a claim written as the result of a grep
  inherits the grep's blind spot without inheriting its qualifier.** `src/domain/apps/app_reach.rs` recorded a
  measured prediction — *a srcdoc app frame inherits the embedder's policy, so the day we add a page
  CSP every app frame narrows with it* — and then, in the same paragraph, this: *"Our page emits none
  today (**grep: no `Content-Security-Policy` and no `http-equiv` in `index.html`**)."* The evidence
  was named, which is why it reads as careful. **The desktop WebView had been sending one the whole
  time**, from `src-tauri/tauri.conf.json`, a file with no `http-equiv` in it and no reason to appear
  in a search of the SPA's HTML.
  ⇒ Measured 2026-11-01, Firefox 149, the floor-policed frame under that exact shipped string:
  **six capabilities the floor grants were revoked on the desktop and nowhere else** — `blob:`
  script, worker, AudioWorklet module, image, `fetch`, and all media (the shell named no `media-src`,
  so it fell back to `default-src 'self'`, inert in an opaque origin). 38/41 bundles call
  `createObjectURL`; every audio app's recorder is a blob worklet; all three VM apps call
  `new Worker`. The operator's report was *"a lot of the apps don't seem to work"* — the shape the
  same paragraph had predicted: *"neither failure would point at the page."*
  ⚠ **The tell is grammatical.** *"Our page"* is one subject; we ship **two deliveries**, and a
  grep of one of them cannot speak for the other. ⇒ **When a claim is about "ours", enumerate the
  deliveries, and state the scope IN the claim** — *the browser emits none; the desktop shell
  emits X* — so a reader can see which half was checked. A one-delivery grep is a one-delivery
  claim.
  ⚠⚠ And prefer an **enforcement point over a prediction**: the paragraph was right, dated, in the
  right file, read by trigger, and changed nothing for three weeks — the identical failure to the
  memory index predicting the `AGENTS.md` size-cap break (`AP65` neighbourhood, 2026-10-29). Now held
  by two: `the_desktop_shells_page_policy_does_not_narrow_the_app_floor` (native, parses the shipped
  conf) and the probe's **S6/S7** (a real engine, same string, same file).
  [AP29, AP56, AP66, D20, `B-52`, `src/domain/apps/app_reach.rs`, `tools/e2e/csp-probe`, `desktop-tauri`]

- **AP69 — An enforcement point is the EMISSION, not the call site.** A `warn!`, a `debug_assert`, a
  lint row or a gate test is enforcement only if something is configured to *receive* it — and
  "configured to receive it" is a **separate fact in a separate file that no compiler and no diff
  relates to the call.** So an inert enforcement point reads in review exactly like one that works,
  and reviewing the *condition* can never find it.
  ⇒ Measured 2026-11-02 (`B-55`). `src/domain/apps/ingest.rs` carried a `tracing::warn!` written for one
  specific defect, in the right place, with a comment explaining itself: *"**The one place a
  publisher can still fix this.** An app that declares no reach runs under `Reach::DENY` … which
  looks exactly like the app being broken. The bytes are open in front of us here."* **It had never
  emitted anything.** The wasm app and the worker install `tracing-wasm`; `src-tauri` carries
  `tracing-subscriber`; **the native binary — whose entire audience is a publisher at a desk who can
  still fix what it reports — installed neither.** Eight publisher-facing warnings were unreachable
  (`apps/ingest.rs` ×3, `apps/read.rs` ×3, `domain/content_site/static_export.rs` ×2). The same
  `--ingest-apps` run printed **nothing** before the fix and **two warnings** after it.
  ⚠ **The cost of an unheard channel is not one missed warning, it is everything it ever carried.**
  The first run after a subscriber existed also surfaced `debug_open_grants is DEPRECATED (F27 §3.7,
  removed v7.75)` — the kernel telling us a call site is scheduled for deletion (`B-59`). Two
  findings, one of them a corpus-wide census, from switching on a channel that had always been
  switched off.
  ⇒ **When you add one: run the path and SEE the output.** When you review one: ask **who is
  listening** before asking whether the condition is right. When a diagnostic exists for a bug you
  are currently debugging and is silent, suspect the channel before concluding the condition is
  wrong — the October census that produced `AP-C6` was built from a stale `dist/` **because this
  warning could not be read instead**, so one inert channel caused a second, separate wrong claim.
  ⚠ **Third correct-but-inert artefact in three sessions** (`AP68`'s prediction; the memory index
  predicting the `AGENTS.md` cap break). The pattern is not carelessness — all three were *written
  by someone who had understood the problem*. What they lacked was a receiver.
  [AP56, AP68, D20, `B-55`, `B-59`, `src/main.rs` `native_logging_init`, `src/domain/apps/ingest.rs`,
  `method-how-we-measure`]

- **AP70 — An enforcement point has to be READABLE BY THE PARTY THAT MUST ENFORCE, and a rigorous
  check in the wrong file is indistinguishable from no check at all.** `AP69`'s sibling and a
  different failure: there, nobody was listening; here, **the declaration is correct, complete,
  two-sided and reviewed — and lives where its enforcer cannot load it.**
  ⇒ Measured 2026-11-02 in `entity-apps` at `5c9a6df0` (`AP-12`, `B-55`). Their `NETWORKED` table is
  the best-disciplined gate in either tree: *"its value is not a sentence — it is the app's DECLARED
  ORIGIN ALLOWLIST"*, asserted **both** ways (every origin in the bundle is declared; every declared
  origin is actually reached, *"else delete the entry"*), refusing a stale entry, refusing an empty
  one, and **refusing to derive itself from the app's own `SOURCES` table** because *"deriving it
  would make adding an origin to the app silently widen the gate."* It contains the complete, correct
  answer for all five networked apps, split by element kind, with reasons. **It is in `test/run.js`,
  which no host loads** — so five apps shipped with no network, an operator found it in a real
  deployment, and the browser seat diagnosed what the publishing seat already knew and had written
  down. Their own launcher enforces nothing either (`templates/index.html:205`: `sandbox` + three
  `allow=` tokens, no CSP; `:729` assigns `srcdoc` with no injected policy), and their dev loop drops
  the policy the product ships with (*"Runner builds the `--dev` shape, so they run WITHOUT their
  CSP"*).
  ⚠ **The tell is that the gate's rigour makes it LESS likely to be questioned**, not more: a
  two-sided falsifiable check reads as the problem being handled. ⇒ **When reviewing a declaration,
  ask which process reads it at the moment it must bind** — if that process cannot open the file, the
  artifact is documentation. And when *we* file an ask against another seat, ask the same of our own
  side first: **ours was audible in a `warn!` nobody subscribed to** (`AP69`), **theirs was legible
  in a test file no host loads.** One defect, two trees, same shape, same week.
  [AP56, AP69, D20, `AP-12`, `B-55`, `tools/e2e/csp-probe`, `src/domain/apps/app_reach.rs`,
  `method-how-we-measure`]

- **AP71 — Two seats converging independently is evidence about the SEATS, not about the world, until
  at least one of them read the canonical source.** *"We arrived at the same answer separately"* is
  the strongest-feeling signal available in a design review and it is worth almost nothing when both
  parties derived it from the same gap.
  ⇒ Measured 2026-11-02, against our own document the same day. `REVIEW-2026-11-02-a` §1 compared
  `entity-apps`' `CONTRACT.md` against our `DESIGN-2026-09-13` and concluded: *"Two documents,
  converged independently on the hard parts … **that is the strongest signal either of us has that
  the model is right.**"* Five specific agreements were listed, and all five are genuinely good.
  ⛔ **Both documents were drafts of a record that already exists, normatively, unread by either
  seat** — `DOMAIN-LOCAL-FILES` **v1.5**, `Status: Active`, 1117 lines, carrying the file entity, the
  directory entity and entry, mounts as `root-config`, bi-directional sync (§5 reverse write, §6
  watcher), the §7.1 per-folder `grant-entry`, §8.3 path security and an Appendix A code table —
  **implemented in `entity-core-rust` and `entity-core-go`, with a desktop mount UI in
  `entity-workbench-go`, and the feature already enabled in our own `Cargo.toml`.** The convergence
  was real and was *not* evidence the model was right; it was evidence that two app-tier seats share
  one blind spot. ⭐ **Reading the spec immediately produced four findings neither draft had**
  (`A-97` read-is-an-import, `A-98` list-does-not-page, `A-99` three chunk defaults, `A-100` what a
  version is) — and two places where the *app* seats' requirement is better than the normative text,
  which is the finding that could only exist once both were on the table.
  ⚠ **This is `AGENTS-STANDARD`'s own honesty rule arriving in design review rather than in
  conformance** — *"a cohort all passing one author's vectors is cohort-consistent, not independent
  convergence"* — and `D12` (read canonical sources) is the discipline it falsifies. ⇒ **Before
  citing agreement between two implementers as evidence, name the canonical document and say whether
  either of you opened it.** A review that compares two drafts to each other has measured their
  similarity and nothing else.
  ⚠⚠ **NARROWED 2026-11-03 by the counterpart this was earned against, and their correction is more
  precise than the rule was.** `entity-apps` had **read** `DOMAIN-LOCAL-FILES` — `MODEL.md`,
  `DATAFLOW.md` and their 10-26 storage research all cite it, §4.1's lazy-by-read included. What
  neither seat had done was **project its record**. ⇒ the test is not *"did either of you open it"*
  but ***"did either of you BUILD ON it"*** — citing a canonical source and deriving your shape from
  it are different acts, and this entry conflated them for a day. The conclusion is untouched: two
  seats drafting a parallel record while citing the normative one is the same blind spot, and the
  citation made it *harder* to see, not easier.
  ⭐⭐ **THE CONVERSE, added 2026-11-03, and it is what keeps this rule from forbidding the thing it
  should encourage.** This entry says agreement between two implementers measures their similarity.
  **It does not say convergence is worthless — it says convergence is worth exactly as much as the
  independence of the lineages.** Measured the same day, in the other direction: our `AP-15` ask to
  `entity-apps` (*`available()` must distinguish **no host** from **host present and declining**, and
  a standalone fallback must not fire in the second case*) turns out to be **iOS's `.restricted` vs
  `.denied` distinction**, one layer up — a four-state authorization Apple has shipped to hundreds of
  millions of people, documented, and published the dead-end for (*deep-linking to Settings is useless
  in the `.restricted` case*). Likewise our 07-12 object-capability research and the 11-03 mainstream
  pass landed on **one mechanism** (*the person's choice is the grant*) from opposite directions.
  ⇒ ***Convergence with mature prior art that has already shipped the thing and published its own
  failures is the strongest evidence available to us*** — the opposite end of the same axis from two
  app-tier seats agreeing. **The test is not "did we agree" but "could we have agreed by sharing a
  blind spot":** two seats reading each other can; a seat and a decade-old shipped platform cannot.
  ⚠ And the practical consequence, which is the part that changes behaviour: **when a rule of ours
  turns out to match a mainstream platform's, go and read what that platform learned NEXT** — `AP-15`
  was right and iOS had already found the two further consequences we had not (the deprecated query
  that answers the new world in the old vocabulary, and metadata needing the same scoping as data).
  [`RESEARCH-2026-11-03-a`, `AP-15`, `B-64`]
  ⭐ **Second instance, 2026-11-03, and this one is ours alone:** we reviewed
  `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 2 in full on 2026-10-20, filed twelve findings
  (`A-81`…`A-92`), implemented §7 — and never asked what the other eleven sections would cost us to
  implement. The operator then described §§0–6 from scratch, in their own words, as a new idea
  (`B-62`). ⇒ ***Reviewing a specification is not reading it as its implementer, and the review that
  produces findings is the one most likely to feel like it did.*** ~~Candidate; not promoted until a
  third shape.~~ **The third shape arrived the same day — see AP72, which is where this class now
  lives.**
  [D12, AP56, AP68, AP72, `A-97`–`A-103`, `AP-13`, `AE-3`, `B-56`, `B-61`, `B-62`,
  `docs/plans/REVIEW-2026-11-02-b-…`, `docs/plans/REVIEW-2026-11-03-a-…`,
  `cross-impl-and-vocabulary`]

- **AP72 — A document's account of your system is not evidence about your system.** The third shape
  of AP71's class, and the sharpest: not *we did not read the canonical source*, and not *we read it
  without reading it as its implementer*, but ***we read it and let its summary of us stand in for
  us.*** A specification's description of the deployed state is a **claim about your code**, and the
  only thing that settles it is your code.
  ⇒ Measured 2026-11-03. `PROPOSAL-APP-CONVENTION-APPLICATION` §8 says of its own cutover: *"No
  compatibility shim … **both sides move once**."* Two documents of ours — `DESIGN-2026-11-03-a` §5
  and `B-62` — read *both sides* as *both repos*, concluded the format change touches `entity-apps`'
  build, and held the whole exchange plane out of a release window on that basis. ⛔ **`entity-apps`
  mints no entities.** Their build emits `dist/index.json` + `dist/<id>.html`; **this repo authors
  every entity in §8's "deployed" column from them** — `publish --ingest-apps`
  (`domain/content_site/publish.rs:220`) → `apps/ingest.rs` → `apps/format.rs:16,18`. The two sides of that
  sentence are **our own publisher and our own reader**, the corpus cutover is **one republish of
  ours**, and the release-sequencing decision inverted once the file was opened
  (`REVIEW-2026-11-03-b` §2).
  ⚠ **What makes this worth its own entry rather than a line on AP71:** the document was *right*.
  §8's migration table is accurate line for line — we verified it against seven of our own source
  files nine days earlier and it matched every row. **The error was reading its scope instead of
  deriving it.** An accurate table is the most likely thing in the world to be over-trusted on the
  one sentence beside it that nobody checked, and a wrong *scope* is invisible to exactly the
  verification that confirms the *contents*.
  ⭐ **The tell, and it is cheap to look for:** a sentence about your system that you cannot name the
  file for. "Both sides move once" had no file behind it in either of our documents; every other
  claim in both had one. ⇒ **When a plan rests on a spec's statement about who does what, cite the
  symbol and path that implements it** — the charter's own `(symbol, path, commit)` rule, applied to
  a premise rather than to a finding.
  *Three instances, three shapes, nine days: a parallel record drafted beside a normative one
  (AP71) · a spec reviewed but never read as its implementer (AP71's second) · a spec's account of
  our code trusted over our code (this one).* ⚠ **The class refines universal `D12` (read canonical
  sources), which is not ours to renumber**, so it stays an anti-pattern here and the
  generalization is **owed upstream** to the methodology rather than minted as a local discipline —
  recorded on `TRACKER-<coordination-tree>.md`. It has also now bitten two other seats
  (`entity-apps`, and `entity-workbench-go` via `AP58`), which is the argument for sending it.
  *Per-diff question:* **does this diff rest on a claim about our own code that I got from somebody
  else's document — and did I open the file?**
  ⛔⛔ **FOURTH INSTANCE, 2026-11-03, hours after this entry was written, and it is the one that
  produces the enforcement point.** Two research documents were authored on *application
  permissions* and *onboarding / identity / provisioning*: five external platforms read from their
  own documentation, our own `src/` measured — and **the ecosystem's canon on the same two subjects
  never opened.** What was there: `EXTENSION-IDENTITY` v3.10 + `EXTENSION-QUORUM` v1.2 +
  `EXTENSION-ATTESTATION` v1.2 (all Active) · `ARCHITECTURE-IDENTITY-INFRASTRUCTURE.md` (629 lines,
  a five-rung deployment progression naming **our exact position** as *"§5.1 V7-only (floor) …
  single-device, acceptable-loss, no recovery … **conformant**"*) · `EXTENSION-ROLE` v1.5 (templated
  grant derivation — the answer to the operator's *"grants grow and grow with no way to mix and
  match"*) · `EXPLORATION-DEPLOYMENT-SHAPES.md` (1168 lines, **eight** deployment shapes, each with
  its own failure mode) · and **the whole stack implemented in `bindings/sdk/src/`, the crate this
  app links**, reaching our own Shell as the **`bootstrap`** verb we ourselves bound at
  `src/shell/views/shell/binding.rs:416`. ⇒ Three of the four questions the documents routed to arch were
  already answered, one backlog row (`B-66`) asserted the absence of a path **that is in our own
  tree**, and the operator corrected every one of them from memory.
  ⚠ **Note what the first three instances could not teach and this one does: the trigger is not
  "writing about someone else's system" — it is *the subject being one somebody else already
  specified*.** Reading five platforms' docs carefully is what made it feel like research rather
  than guessing. ***Diligence on the outside of a question is the most reliable way to miss that the
  inside is already answered.***
  *Enforcement — a checkable rule rather than an intention:* ⭐ **a document of ours that cites
  external prior art MUST first name the internal canonical document for the same subject, or record
  the named search that found none** — searching `../entity-system-architecture/specs/`,
  `../../<archive-tree>/entity-core-architecture/docs/` (the legacy arch tree; not a sibling here — the path
  was ../entity-core-architecture/docs/ until 2026-11-22 (g), which resolves to nothing), and `../entity-core-rust/bindings/sdk/src/` for the subject
  noun, and saying so. ⚠ Both arch trees, because `EXPLORATION-DEPLOYMENT-SHAPES.md` is cited by five
  documents in `entity-system-architecture` and **lives in `entity-core-architecture`** — a
  single-tree search finds nothing and prints identically to a clean scan, which is
  `AGENTS-STANDARD`'s path-keyed-scanner warning in a new place.
  [AP71, D12, AP56, AP58, `B-62`, `B-63`, `B-66`, `src/domain/apps/ingest.rs`,
  `src/shell/views/shell/binding.rs`, `docs/plans/REVIEW-2026-11-03-b-…`,
  `docs/plans/RESEARCH-2026-11-03-{a,b}-…`, `docs/plans/DESIGN-2026-11-03-a-…` §5,
  `cross-repo-routing-and-claims`]

- **AP73 — A capability denied BY NAME is not a capability denied. Ask what else grants it.**
  Our app floor was `script-src 'unsafe-inline' blob:` and we measured, in two engines, that
  `(0, eval)('1+1')` throws and the engine reports `script-src blocked eval`. That measurement was
  **correct and the conclusion drawn from it was false**: an app under that policy can
  `createElement('script')`, assign `textContent`, and run anything it likes — no `'unsafe-eval'`
  required. We shipped the floor calling it *"no code capability is ambient"*, routed `A-109`
  asking which `requires` word covers the *other* route we had noticed (a `blob:` AudioWorklet
  module), and arch answered that the hole was theirs and larger than we had seen:
  `PROPOSAL-APP-CONVENTION-APPLICATION` **DRAFT 3 amendment 1** now defines `eval` as **any script
  source that runs code the release does not contain** — `'unsafe-eval'`, unpinned
  `'unsafe-inline'`, or a `blob:`/`data:` script source.
  ⚠ **What makes this its own entry and not an instance of "a derivation is not an enforcement":**
  the enforcement *was* measured, in both engines, with a control arm. The probe asked *is this
  token refused* and the answer was yes. **The defect was in the question** — one of several routes
  to the same capability, chosen because it was the one with a name. A refusal arm is only as
  honest as the enumeration of what else would do.
  ⭐ **The tell, and it is checkable:** a grant whose arm count is **one**. The `eval` arm was a
  single probe; `connect` had three (fetch · image · media) because §7 made us enumerate the kinds.
  ⇒ **For any capability you claim to deny, name at least two mechanisms that would deliver it and
  probe both** — here `eval-string` and `inline-injected`, which is the pair the probe's S10 now
  keeps side by side: under the old floor the first is refused and the second is admitted, in
  Firefox 149 and Chrome.
  *Enforcement:* `tools/e2e/csp-probe` scenario **S10** (the old floor, kept as a scenario
  precisely so the pair stays visible) and
  `app_reach::tests::the_capability_is_the_shape_and_not_the_token`, which asserts
  `ScriptSources::provides_eval()` off the **shape** and never off a token.
  *Per-diff question:* **this diff refuses a capability — by what name, and what else in the
  policy, the sandbox or the payload would deliver the same thing?**
  ⚠ Candidate, not a discipline: one instance. The adjacent one is `AE-2`'s `font-src 'none'`
  (a denial for one element kind while the three beside it granted the same local schemes), which
  is the mirror image — *granted everywhere but here* rather than *refused by name only* — and if
  a third arrives in either shape this becomes **D28**.
  [`src/domain/apps/app_reach.rs`, `src/domain/apps/script_pin.rs`, `tools/e2e/csp-probe/probe.py` S1/S9/S10, `B-71`,
  `A-109`, `A-111`, `AE-5`, arch `ROUTING-2026-11-03-e-entity-browser-rust-entity-apps-…` §3]

- **AP74 — A cutover to a new format is safe only once the new format can express everything the
  old one DECLARED. Count the declarations, not the types.** `PROPOSAL-APP-CONVENTION-APPLICATION`
  §8 is a migration table with one row per deployed shape, and our plan of record — written into
  `B-62` and into the 11-03-c handoff as *"increment 2b: wire the live publish to emit the §2.4
  shape"* — read it as a set of renames and scheduled the writer flip next. **It is not.** Our
  writer emits one shape (§8 forbids a dual encoding), so the flip is atomic for **every**
  declaration at once, and at DRAFT 3 the new shape could carry exactly one of the six things the
  deployed catalog entry declares (`x-eval` → `requires`). ⇒ **flipping would have dropped `reach`
  for the whole corpus** — which is `B-55` (*every networked app is dead*) reintroduced **as a
  format change**, on a path where the app's own failure points at the app rather than at the
  publish that caused it.
  ⚠ **What makes this its own entry rather than an instance of "read the canonical source"
  (D12/AP72):** the table was read, and it is **correct in every row**. Five rows are renames and
  one (`x-assets` → `datasets`, §2.3) is a **new subsystem**, and nothing in a table's shape
  distinguishes those — a row is a row. The failure is counting *types* (two entity types move) when
  the atomic unit is *declarations* (six keys must all have somewhere to go).
  ⭐ **The tell, and it is cheap:** for each key the old shape carries, name the field it lands in
  **and whether that field exists**. Six rows, six answers; the one answer that was *"a subsystem
  nobody has built"* is the schedule. We did this as a `git grep` over the publisher's 58 manifests
  and it cost minutes: `x-files` 14 · `x-workspace` 12 · `reach` 7 · `x-assets` **5** · `x-eval` 2 ·
  `x-opens` 1 · `x-mounts` 0.
  *Enforcement:* `AppRequests::from_legacy_entry` destructures the deployed entry **exhaustively,
  with no `..`** — a field added to `AppEntry` is a compile error until someone decides where §8
  sends it (AP44's shape, applied to a format migration) — plus
  `Service::provided_by_this_host`, which makes *"can we actually back this declaration today"* a
  predicate with the mechanism named in each arm, so the blocker cannot decay into a remembered fact
  in a handoff.
  *Per-diff question:* **this diff moves a stored or published shape — list what the old shape
  declared, and name the field each declaration lands in on the other side.**
  ⭐⭐ **Refinement, earned the same day by the operator reading the report (2026-11-03):** when you
  name the gap, say whether it is the **mechanism** or the **shape**, because they schedule
  differently and the words are easy to swap. Our one blocking row was written up as
  *"`x-assets` → `datasets`: not built"* — and the operator caught it immediately, because the VM
  apps have served guest images out of asset bundles since September. The mechanism has shipped all
  along (`apps::assets`, five apps, `dom::app_assets`, a currency trigger); what is missing is
  §2.3's **vocabulary** (`datasets` on the release, `app/application/dataset-index`, with fields our
  index does not carry). ⇒ **adapter, not subsystem** — a day, not a sprint. *"We do not support
  datasets"* and *"we do not support app data"* are different sentences, and only the second one is
  alarming; writing the first and meaning the second costs the reader a wrong decision about scope.
  **AP56's shape, one layer up:** a fact filed under the wrong heading.
  ⭐⭐ **Second refinement, earned by building that row (2026-11-04, `B-62` increment 5): the answer
  has a THIRD value, and a row can DELETE a check rather than rename a key.**
  - **Mechanism · shape · wire.** With §2.3's vocabulary built, `datasets` is still *not provided* —
    and now for neither of the first two reasons: nothing hands a release's datasets to the player,
    because the launcher is still wired from the deployed catalog entry. **Three sentences, one
    predicate:** *we do not support app data* · *we do not support datasets* · *nothing connects the
    two things we have built*. A gap report that does not say which one invites the reader to pick.
  - ⭐ **One row of the table was a deletion.** `x-assets` names its index by a **tree path** — a
    mutable pointer, so `ForeignArtifact::AppAssetIndex` and one currency check per bundle per
    launch. §2.3 names it by a **content hash on the release**, which is immutable under R2, so the
    §2.3 side has **no currency trigger at all** and a `ForeignArtifact` variant for it would be the
    exact mistake increment 4a refused for a release. ⇒ **When you check "does the field exist on the
    other side", also ask what the move does to the checks AROUND the field** — a rename that turns a
    pointer into a hash retires a whole state machine, and that is an easier thing to carry forward by
    accident than to notice.
  - ⚠ **And the per-diff question has a level below the key: a value may not map even when the key
    does.** §2.3's `dataset-name` is narrower than our `x-assets` bundle name (no `.`, no `_`), so
    the conversion refuses rather than rewrites — a renamed dataset is a different dataset. Measured
    before relying on it: all **13** bundle names across the 5 declaring apps are valid dataset names
    at `entity-apps` `d263c2f9`, gated as a census so a sixth declarer that is not cannot pass
    silently.
  ⭐⭐ **Third refinement, earned by the READER (2026-11-04, `B-62` increment 6b): the thing the new
  shape cannot express may be something the HOST invented — and the host's own groupings key durable
  state.**
  - §8's table has a row *"sets `games`/`apps` as path segments"* whose right-hand column is
    **blank**, and five increments of the cutover walked past it, because every earlier question was
    about a *publisher's* declaration. This one is ours: the set is decided by
    `apps::paths::set_for_type` from the publisher's `type`, §8 splits `type` into `category`
    (presentation) + `payload_kind` (runtime), and **both slots are already occupied** — so a minted
    release cannot say *this is a game*.
  - ⛔ **And it was load-bearing twice**: the Games chip (whose written rule is *set wins over
    category, deliberately*) and **every path a person's own state hangs off** (save · backups ·
    workspace prefix · window size key are keyed `{set}/{id}`). A regrouping therefore moves state —
    R8's failure arriving through a door nobody had drawn.
  - ⇒ **The per-diff question gains a second pass: list what the old shape declared, then list what
    the HOST derived from it and what that derivation keys.** The second list is the one nobody
    writes down, because it is not in anybody's spec.
  - ⚠ The tempting fix is the trap: `category` happens to partition this corpus exactly (the five
    game-ish words hold precisely the 17 `canvas-game` entries at `d263c2f9`), so a fold *looks*
    free — and would re-sort a person's apps, and their save paths, the day a publisher renames one.
    §7's *declared, never derived*, one axis over. Routed as `A-113`; the host-side answer
    (`apps::launcher::set_for_release`) keeps the set a **deployed catalog in this profile** filed
    the app under, which is exactly the cohort that has state, and degrades **visibly** for new
    profiles rather than silently.
  ⚠ Candidate, not a discipline — but **three refinements in two days, and the reader's instance is
  the first that reached a shipped surface.** The promotion condition stated in the second
  refinement (*"the same error on a reader rollover"*) is now met in spirit: it was a reader that
  found this one. Held at candidate on a technicality — nothing shipped broken, because the gap was
  found by building the reader rather than by a person losing a save — and a fourth instance makes
  it **D28** without further argument.
  [`src/domain/apps/requests.rs`, `src/domain/apps/release.rs`, `src/domain/apps/datasets.rs`, `src/domain/apps/launcher.rs`,
  `B-62` increments 3 · 5 · 6b, `B-55`, `B-57`, `A-112`, `A-113`,
  `entity-apps` `3b3b9a7f` and `d263c2f9`,
  `PROPOSAL-APP-CONVENTION-APPLICATION` DRAFT 3 §2.3/§6/§8]

- **AP75 — A byte-scanning parser that slices a `&str` at a COMPUTED offset panics on the first
  multi-byte character. Compare bytes, or the renderer dies on an accented letter.**
  `script_pin::tag_name_at` asked *"does a `script`/`style` tag open here"* by slicing
  `doc[at + 1 .. at + 1 + name.len()]` — an offset from arithmetic, not from a delimiter it had just
  matched. Any `<` whose next six bytes end inside a multi-byte character took the **whole renderer**
  down with `byte index N is not a char boundary`: **`<p>Café` is enough.**
  ⛔⛔ **What made it serious is where it ran.** The scanner derives the pinned `script-src` policy,
  so it runs on the **render path** for every app the launcher opens — and `render_player` has
  already cleared the container by then, so the window came up **empty, with nothing said**
  (`D13`'s frozen-app shape, reached from an app document containing an ordinary accented letter).
  It had been one character away since the pinned policy shipped, on **both** arms: a legacy bundle
  pins by hash too.
  ⚠ **Why no gate caught it:** every other slice in that scanner indexes from an ASCII delimiter it
  just matched (`<`, `>`, a lowercased `find`), so they are boundary-safe by construction and the
  file reads as careful. The corpus is ASCII-heavy enough that 55 real bundles never hit it, and
  every fixture in the suite was ASCII — **the test data shared the bug's blind spot**.
  ⭐ Found by a fixture written for something else: the §2 reader's e2e document happened to contain
  a `§`. ⇒ **put a non-ASCII character in every document fixture you own**, and say in the fixture
  why it is there, or the next person trims it.
  *Enforcement:* `a_multibyte_character_after_a_tag_does_not_panic_the_scanner` — 2/3/4-byte
  characters at every offset the six-byte window can straddle, plus `<p>Café`; falsifiable by
  restoring the `&str` slice, which panics rather than fails. And the general form, which is the
  part to carry: **a `&str` index is a boundary assertion.** `s[a..b]` where either endpoint is
  arithmetic is an unchecked claim about UTF-8; `s.as_bytes()[a..b]` with
  `<[u8]>::eq_ignore_ascii_case` makes the same comparison and cannot panic.
  *Per-diff question:* **this diff indexes a string — is every endpoint a delimiter the code just
  found, or is one of them arithmetic?**
  [`src/domain/apps/script_pin.rs`, `B-62` increment 6b, `B-71`, `tests/e2e_worker.rs`
  `a_release_read_app_runs_on_the_direct_arm`, `src/shell/views/games/fixtures/release_probe.html`]

- **AP76 — A capability is denied only when EVERY mechanism that delivers it is denied. A refusal
  established for one vector, written down as the capability, is a hole with a safety claim on top
  of it.**
  `src/domain/apps/app_reach.rs`'s **"what is NOT enforced here"** section — the one place a reader goes to find
  holes — said `links` was *"denied today by structure rather than by this policy"*. `links` is two
  mechanisms wearing one word:

  | the vector | what governs it | was it denied? |
  |---|---|---|
  | open an outside page in a **new** browsing context | `sandbox`'s `allow-popups`, which no tier grants | ✅ yes, by structure |
  | navigate **this frame** to an outside page | the **embedder's** `frame-src`, which the browser delivery did not have | ⛔ **no — wide open** |

  So `location = "https://outside/?" + data` was an outbound channel for every embedded app with
  `Reach::DENY` in force, every ordinary road (`connect-src`, `img-src`, …) shut, and no violation
  anywhere. **Measured live in both engines before it was closed**: an app granted nothing reached an
  ungranted origin, while its `fetch` to that same origin was blocked.
  ⚠ **Nothing was careless, and that is the point.** The mechanism named was real, the denial named
  was real, and the sentence was written by someone deliberately auditing for gaps. The failure is
  structural: **the capability was the unit of the claim, and the mechanism was the unit of the
  evidence.**
  ⭐ **Second instance in two days, which is what promotes it** — DRAFT 3 amendment 1 was the same
  shape one capability over: `eval` was reported as denied off the absence of `'unsafe-eval'`, while
  a script assembled from a string ran anyway. Two capabilities, two mechanism-shaped blind spots,
  both in a module whose whole job is to say what is granted.
  ⚠ **And it recurs in feature DETECTION, not only in denial** — same session, measured: Firefox has
  `FileSystemDirectoryHandle`, `createWritable` and the directory iterator, and **no picker at all**,
  so a check on the handle types reports *"we can do folders"* and is **wrong about whose folders**.
  ⇒ detect the **mechanism you need** (`showDirectoryPicker`), never the capability's furniture.
  *Enforcement:* `app_reach::tests::both_deliveries_agree_on_the_frame_navigation_boundary` (equality,
  not compatibility) · `the_browser_page_policy_carries_only_the_navigation_boundary` ·
  `the_navigation_boundary_admits_every_frame_surface_this_host_mounts` — all three falsified (a
  second directive reds one; removing the tag reds all three) · `csp-probe` arms `N1`–`N4`, where
  `N1` is a control that must **succeed at exfiltrating** or the run is measuring the rig.
  *Per-diff question:* **this diff says a capability is denied — list the mechanisms that deliver it,
  and name the enforcement point for each. If one has no enforcement point, the capability is
  granted.**
  [`src/domain/apps/app_reach.rs`, `index.html`, `tools/e2e/csp-probe/`, `ROUTING-2026-11-04-d-entity-system-architecture-…`,
  `ROUTING-2026-11-04-b-entity-system-architecture-…` §2]

- **AP77 — A check keyed on an IDENTIFIER rather than on a ROLE goes blind the day the identifier
  moves, and prints byte-identically to a clean run. Renaming a type tag silently un-covers every
  `==` against it.**
  `publish --verify`'s closure arms are `if entity.entity_type == SOME_TYPE`. `B-62` increment 5
  renamed `app/app-asset-index` to §2.3's `app/application/dataset-index` — a deliberate, reviewed,
  spec-driven rename. The arm keyed on the old tag **kept compiling, kept running, and stopped being
  true of anything.** So after the writer flip (increment 6c), deleting a file that a dataset index
  DECLARES made `--verify` report *"every pointer resolves and every body hashes to its address"* and
  **exit 0** — a published tree that is broken and says it is clean, which is the one outcome that
  verb exists to prevent.
  ⚠ **Nothing in the toolchain can see it.** `==` against a `&'static str` is valid code whose truth
  value moved; there is no unused-variant warning, no `#[non_exhaustive]`, no clippy lint, and the
  diff that caused it does not mention the file that broke. **It was found by a gate going quiet** —
  an existing, passing, falsified gate that stopped failing when it should have.
  ⭐ **The ecosystem standard already carries the same sentence one domain over**, which is what
  makes this a pattern rather than an incident: *"any scanner of yours keyed to a PATH rather than to
  a counterpart goes blind the day a counterpart moves, and prints byte-identically to a clean
  scan"* (`AGENTS-STANDARD.md`, the outbox watermark). Two instances, two domains, identical shape.
  ⇒ **the fix is not "add the arm" — it is a CENSUS behind the `==`.** Enumerate the roles, derive
  the population from reality rather than from the code's own list, and require every member to be
  classified.
  *Enforcement:* `content_site::publish::tests::every_projected_entity_type_is_either_verified_or_
  declared_closureless` — it walks a **real projection** carrying every axis, decodes every body at
  its content address, and requires each tag to be in `PROJECTED_TYPES_WITH_A_VERIFY_ARM` or
  `PROJECTED_TYPES_THAT_DECLARE_NO_CLOSURE`. It does **not** ask the code what it covers, which is
  why the rename cannot fool it. Falsified by re-enacting the exact rename: red, naming the type.
  Anti-vacuity is asserted twice (the projection must be non-trivial, and both lists must be
  exercised by it).
  ⚠ **Writing the census found three types nobody had classified** (`system/peer`,
  `system/peer/published-root`, `system/signature`) — so the population was already wider than any
  reader believed, which is the second half of the finding.
  *Per-diff question:* **this diff renames or adds an identifier that something matches on — what
  matches on it, and is the match's population DERIVED or LISTED? A listed population is a check
  that will go quiet.**
  [`src/domain/content_site/publish.rs`, `src/domain/apps/datasets.rs`, `src/domain/apps/release.rs`, `B-62` increment 6c]

- **AP78 — A DE-DUP KEY must be keyed on everything the request varies by, and the only way to
  guarantee that is to make the key's own definition the only thing that decides. An opaque `scope`
  parameter hands that decision to every call site, and one of them will get it wrong SILENTLY.**
  `B-76` fanned the Apps launcher out over N publishers. `FetchWhat::key(scope: &str)` took one
  opaque string, and this window has **two independent de-dup sets** — `refreshed` (once per
  window-open) and `fetching` (in flight right now). The fan-out pass re-scoped `refreshed` and both
  deployed arms by publisher and **missed `fetching`**, which `ensure_fetched` computed itself as
  `what.key(set)`. So publisher 1's §2.4 catalog took the key `games:application-catalog` and
  publishers 2..N hit `if self.fetching.contains(&key) { return; }` and were dropped.
  ⛔ **One fetch where five were due, and the failure is TOTALLY silent**: no error, no 404, no
  refresh-ledger entry, no `LauncherNote`, nothing on screen. Measured in a browser as *zero apps
  over a four-publisher federation* while `list_origins` was correctly returning all five the whole
  time — so every instrument pointed at the wrong half of the system.
  ⚠ **It is `AP44` with a cache key as the subject** (*guarding the path you happen to be looking at
  is the defect, not the fix*), and it happened **in the same session that sentence was quoted in a
  commit message**, which is the whole argument for writing it down as its own entry: the general
  rule did not stop the specific instance.
  ⇒ **the fix is the SIGNATURE, not the call site.** `FetchWhat::key(publisher, set)` derives the
  scope per kind — §2.4's catalog deliberately omits the set (one per publisher, so two sets must
  share a key or the convention's single mutable pointer is fetched twice per open), the deployed
  catalog and a bundle carry both. No caller can choose wrongly because no caller chooses.
  *Enforcement:* `views::games::tests::a_fetch_key_separates_publishers_and_joins_a_publishers_two_
  sets` — publishers separate, one publisher's two sets join, and all three kinds are pairwise
  distinct (a shared scope makes a cross-KIND collision possible too: an in-flight deployed catalog
  must not suppress a §2 fetch). Falsified by restoring the set-only scope.
  *Per-diff question:* **this diff adds a dimension to something that is cached, de-duped, or
  memoized — how many keys cover that thing, and does EACH of them carry the new dimension? Count
  them; there is rarely one.**
  [`src/shell/views/games/mod.rs`, `B-76`, `B-78`]

- **AP79 — A PURE DECISION behind an arm `cfg` is a decision no native gate covers. The cfg line is
  the coverage boundary, and nothing warns you that you put a rule on the wrong side of it.**
  `AP78`'s bug lived in `FetchWhat::key` — pure string formatting, no web types, no I/O — under
  `#[cfg(target_arch = "wasm32")]` because it sat in a file whose *renderer* is wasm-only. So `make
  test` could not reach the one function whose correctness decided whether four publishers out of
  five were fetched at all, and the defect was findable only by driving a browser.
  ⚠ **This charter already states the rule and the cfg quietly exempted the code from it**:
  `apps::launcher`'s own module doc says *"deliberately pure and native-gated … every decision about
  what the list is is here, where `make test` reaches it"* — and the decision about what gets
  **fetched** was next door, on the other side of a cfg, with no such sentence. `registry_browser::
  output::opens` carries the same observation from the opposite direction (*"the renderer is
  wasm-only, so a rule living there is unreachable from `make test`"*), which is what makes this a
  pattern: two modules independently noticed the hazard and a third was already in it.
  ⇒ **gate the cfg, not just the code.** A pure function has to earn its arm cfg; the default is
  native. `ForeignArtifact` was native already, so nothing in `FetchWhat` needed the gate — it was
  inherited from its neighbours.
  *Enforcement:* the cfg is removed and `AP78`'s gate now reaches it. ⚠ No linter asserts this
  class yet; the per-diff question is the control.
  *Per-diff question:* **does this diff put a pure decision — a key, a predicate, a sort order, a
  refusal — inside an arm `cfg`? If a native test could have caught the bug and cannot reach the
  code, move the code, not the test.**
  [`src/shell/views/games/mod.rs`, `B-78`]

- **AP80 — A DISTINCTION CARRIED IN DATA is enforced only where it is READ. One consumer that
  collapses it is where the rule stops — and while it is collapsed, the two WRITERS are
  interchangeable, so the fixtures drift with it and nothing can see either half.**
  The site-origins registry marks every row `deployment` or `user`, and the mark is load-bearing:
  `adoption_decision` refuses to overwrite a user row (D25), and `withdrawn_rows` refuses to
  un-name one (*"peers the reader went and got, which no deployment document has any claim
  over"*). ⛔ **`views::games::app_sources` read the listing and dropped the mark.** So resolving
  one name and pressing one button — which writes a `user` row through `register_route` — put that
  publisher's **entire app catalog** in the person's launcher, permanently, with nothing saying so
  and no way to remove it. *Browse* and *install* were the same act for the whole life of the
  surface, and `B-76`'s fan-out made it N publishers wide.
  ⚠⚠ **The second half is what makes this its own entry.** Three gates used
  `origins::set_origin` to mean *"the deployment registered this publisher"* — and it writes
  `SOURCE_USER`. While no consumer read the mark the two writers were **indistinguishable**, so
  the fixtures were free to pick the wrong one and stayed green; the moment the read honoured the
  mark, three gates were asserting the opposite of their own names. ⇒ *a mark nothing reads is a
  mark nothing checks, in the product **and** in the rig.*
  ⚠ **It is not `AP77`.** There the identifier moved and a `==` went blind; here the data was
  correct throughout and one reader threw a field away. Same symptom — a check that prints
  identically to a clean run — by the opposite mechanism.
  ⇒ **the fix is a listing that cannot drop it** (`origins::list_origins_marked`, with the mark
  riding the row *through* the supersession resolve — the carry-forward arm emits a row under an id
  that has no registration, so a lookup afterwards would answer about a peer that was never
  registered), plus a **pure** decision that consumes it (`apps::sources::sources_for`), plus a
  test-only `seed_deployment_origin` so a fixture has to say which party it means.
  *Enforcement:* `views::games::tests::a_hand_added_route_is_not_in_the_estate_and_is_still_
  browsable` (both halves in one fixture holding both kinds of row — a one-sided gate passes for an
  implementation that filters *everything*, which **empties** a launcher on the first press) ·
  `origins::tests::the_source_mark_rides_the_row_through_a_rekey` · `the_marked_listing_and_the_
  plain_one_cannot_disagree`. Falsified by dropping the filter: the estate assertion reds with the
  stranger in it.
  *Per-diff question:* **this diff relies on a distinction carried in data — enumerate every
  consumer of that data and say, for each, whether it READS the distinction or collapses it. Then
  check what the fixtures used to write it: if two writers were interchangeable before, at least one
  gate is naming the wrong party.**
  [`src/shell/views/games/mod.rs`, `src/domain/content_site/origins.rs`, `src/domain/apps/sources.rs`, `B-79`]

- **AP81 — A DISCLOSURE SURFACE MUST SHOW WHAT WAS GRANTED, NOT WHAT WAS DECLARED. Wherever the
  host widens a declaration, the true sentence about the publisher is a false sentence about this
  profile.**
  The deployed catalog shape cannot say `wasm` or `worker` (§5.1 has no words for them there), so
  the host widens it at the player's call site —
  `Requires::legacy_catalog_cutover`, the one dated exception to R5 in this crate. The first draft
  of the app detail view (`B-77`(2)) printed `entry.requires`, which for 50 of the 52 built bundles
  reads *"nothing beyond ordinary scripts"* — about a frame the host is about to hand
  `'wasm-unsafe-eval'` and a `blob:` worker policy. Both halves true of different things, and the
  one a person acts on is the grant.
  ⚠ **The general shape is wider than apps:** any place the product supplies a default, a
  cutover widening or a compatibility shim between *what somebody declared* and *what we do*, a
  surface that reads the declaration is reporting the publisher's intent and calling it our
  behaviour. (`B-58`'s consent surface inherits this: §2.5's `granted` is the field it must read.)
  *Enforcement:* `apps::detail::tests::the_deployed_arm_shows_what_the_host_grants_not_what_the_
  publisher_declared` — which asserts the value is **the same function the player uses**, not a
  second expression of the widening. Falsified by swapping in `entry.requires`: red.
  *Per-diff question:* **does this diff show a person a capability, a limit or a policy? Name the
  value the RUNTIME uses and show they are the same expression — if the surface recomputes it, the
  two will disagree the first time the widening moves.**
  [`src/domain/apps/detail.rs`, `src/domain/apps/app_reach.rs`, `B-77`]

- **AP82 — N PARALLEL BOOLEANS FOR ONE FACT: the rule lives in a comment, the wiring is the
  implementation, and a call site that swaps two of them is invisible to every gate.**
  The launcher grid grew `saves_entry`, then `detail_entry`, then a `sources_entry` parameter — all
  three derived from *which launcher this is* (own list · browsing a publisher · built-in
  programs), each documented *"⛔ never while browsing"* in its own comment. The call site passed
  `detail_entry` where `controls_row` wanted `sources_entry`, so **the accounting view was
  reachable from inside a stranger's catalog** — the one place its own doc forbids. `make test`,
  `make lint` and the e2e were all green: the booleans type-check in any order and no native test
  could reach a wasm-only render.
  ⚠ **It was found by driving the real UI in a real engine** (a one-off WebDriver walk over the
  federation), which is the only instrument that was ever going to see it.
  ⇒ **one input, one derivation**: `views::games::stage::launcher_chrome(LauncherKind) ->
  LauncherChrome`, so the only way to be wrong is to be wrong about which launcher you are — a
  mistake a reader can see. ⚠ The same diff split a second pair the same way: `back_label` is now a
  caption and `chrome.back_to_own` is the decision, where one `Option<&str>` had been doing both.
  *Enforcement:* `stage::tests::where_these_come_from_is_never_offered_inside_somebody_elses_
  catalog` · `details_survives_a_browse_and_a_built_in_launcher_offers_none_of_it` — native,
  because the decision is now native.
  *Per-diff question:* **are two or more of this struct's booleans decided by one underlying fact?
  Then the struct should take the FACT. Count the call sites that would still compile with two of
  them swapped.**
  [`src/shell/views/games/stage.rs`, `src/shell/dom/games.rs`, `B-77`]

- **AP83 — A SURFACE THAT COUNTS AND A SURFACE THAT SHOWS MUST AGREE, and building the first is
  how you find out the second was wrong.**
  *Where your apps come from* (`B-77`(3)) was written as a read-only accounting view over the same
  tree the grid renders. On its first run against the four-publisher federation it reported **"This
  profile — here: 5"** over a grid of **17 that contained none of those five**: `sources_for`'s
  estate arm had read *"the registered publishers, and only if there are none, my own tree"*, so
  the moment a deployment registered anybody, a profile that had published apps of its own stopped
  seeing them — no card, no chip, no way in. Nothing was broken in the accounting view; it was the
  **first instrument able to state a number the grid could be measured against.**
  ⚠ **The generalisable half:** an "account" surface over an existing display is not decoration —
  it is a *second expression* of the same question, and the first time two expressions of one
  question disagree, one of them is a defect you have been shipping. Do not quietly make the new
  surface match the old one.
  ⇒ `AppScope::Estate` now always carries `(me, None)` first; four gates that asserted the old
  list were updated in the same commit, each with the reason written at the assertion.
  *Enforcement:* `apps::sources::tests::the_estate_is_what_the_deployment_registered_and_never_
  what_a_resolve_added` (first row is this profile) ·
  `views::games::tests::where_these_come_from_lists_the_estate_and_the_routes_the_grid_does_not`,
  which measures the accounting view and the grid **in one fixture** so they cannot drift apart
  again.
  *Per-diff question:* **does this diff add a surface that COUNTS or SUMMARISES something another
  surface already shows? Put both in one fixture and assert they agree — and when they do not,
  decide which one is wrong before making them match.**
  [`src/domain/apps/sources.rs`, `src/shell/views/games/mod.rs`, `B-77`]

- **AP84 — A DISPLAY HIERARCHY DERIVED FROM AN IDENTIFIER'S STRUCTURE SHOWS A PERSON THE SYSTEM'S
  ADDRESSING AND CALLS IT THEIR FOLDERS.**
  `B-83` asked for *"`kept_files` becomes a folder in My files, per app — not a type"*, so
  `file_tree::path_of` was first written to build `{set}/{app}/{name}` for a kept file and
  `{set}/{id}.json` for a save. It type-checked, every unit test passed, and the Files window's
  five **flat** places each grew **two levels of directory a person has to click through to reach
  one file**: *App files* opened on `📁 apps 1` instead of the file that had been in front of them.
  ⇒ caught by **reading an e2e assertion** —
  `[data-field="files-row"][data-file-name="probe-out.txt"]` at the **root** of that place — not by
  running anything, and not by any gate in the commit.
  ⚠ **The tell is that the information was already on the row.** `{set}/{app}` is how the host
  *keys* the entity; the `owner` column already said *"File Probe"*, in the person's own words. So
  the derivation added depth and **no information** — it converted a label into two clicks.
  ⚠⚠ **And the second half, which is why this is not just a UX note:** the backlog row genuinely
  does call for a folder per app — **but as converged STORAGE**, which moves a person's bytes
  (`R8`) and needs a re-key decision. **A display derivation that produces the same shape is not a
  cheap down-payment on it; it is a different thing wearing its name**, and shipping it would have
  made the real increment look done.
  ⇒ the rule: **a folder exists when a file's own path says so.** Today that is `Workspace` alone,
  where `workspace.rs` stores a relative path that genuinely contains `/` and the window had been
  flattening it into a *name*. Every other place is byte-for-byte as flat as it was.
  *Enforcement:* `file_tree::tests::a_place_whose_files_have_no_path_stays_exactly_as_flat_as_it_was`
  (asserts `folders.is_empty()` for all four flat places, and that the row the e2e presses is at
  the root) · `views::files::tests::a_place_with_no_stored_paths_shows_its_files_at_the_root`
  (the same claim through the window, which is the surface the e2e drives) ·
  `file_tree::tests::a_place_is_never_a_path_segment` (the neighbouring rule: a `Place` carries the
  private/listed distinction, so a place-as-folder puts privacy back in a prefix — `AP57`).
  *Per-diff question:* **does this diff turn part of an IDENTIFIER into a level of a hierarchy a
  person navigates? Name what the new level tells them that the row did not already — and if the
  answer is "nothing", it is depth without information. Then check whether a backlog row asking for
  that shape is asking for STORAGE, because a display version of it will read as done.**
  [`src/domain/files/file_tree.rs`, `src/shell/views/files/mod.rs`, `B-83`, `B-90`]

- **AP85 — A COUNT IS ONLY AS GOOD AS THE READ THAT PRODUCED IT, AND A BLIND READ REPORTS THE
  SUBJECT AS BROKEN.** `B-85` asked whether `system/revision` auto-version fires in a browser. The
  probe counted version heads by **LISTING** `/{peer}/system/revision/` and filtering for `…/head`.
  On the **Worker arm** that listing returns **zero** — for bindings a dispatched **`get` of the
  very same path resolves**. So the probe reported *"the config was accepted and auto-version never
  fired on the Worker arm"*: the exact answer the row was waiting for, in the exact words it would
  have been written up in, and **wrong**. Auto-version fires 3-for-3 on that arm, with head hashes
  byte-identical to Direct.
  ⚠ **Arm zero was already there and was not enough.** An unregistered handler was correctly
  refused (404) on both arms, so the *dispatch* was proven sound — and that is precisely what made
  the 200-with-no-effect look like a verdict about the subject. **The control validated the WRITE
  path; the defect was in the OBSERVATION path**, which had no control at all.
  ⇒ the rule: **when a measurement's answer is a count, the read that produces it needs its own
  control** — read the same fact two ways, and treat a disagreement as a finding rather than
  picking the one that confirms the story. Here the second way was `get` at an **exact path derived
  from the handler's own answer** (`config_path` → `head`), never from a hash we recomputed, which
  would have been a second expression of `prefix_hash` able to be wrong in exactly the way that
  reads as *"no version"*.
  ⚠ **And the disagreement was itself worth more than the answer:** `list` blind to what `get`
  resolves, on one arm, is a routable defect (`K-20`) that nothing else in this tree was positioned
  to notice.
  *Enforcement:* `revision_probe::head_hash` reads by `get` and `heads_by_list` keeps the other
  reading beside it, both in the report · `ProbeReport::trustworthy` makes an untrustworthy report
  read `INCONCLUSIVE` and never `false`, because *"the dispatch cannot refuse"* and *"it did not
  fire"* are identical in a count of zero ·
  `revision_auto_version_in_a_browser_{direct,worker}_arm` assert the per-arm `list` count, so a
  fix upstream flips a gate loudly instead of quietly agreeing.
  *Per-diff question:* **if this diff concludes something from a count, what read produced the
  count, and is that read known to work on every arm it will run on? Name the second way you
  checked.**
  ⭐⭐ **SECOND INSTANCE, 2026-11-07, AND THE POLARITY IS INVERTED — WHICH IS WHY IT IS RECORDED HERE
  AND NOT AS A NEW ENTRY.** `B-98`(2)'s drift gate compares every registered handler's
  `operations()` against the op list its registry entity advertises. `HandlerRegistry::patterns()`
  returns **peer-qualified** keys (`/{pid}/system/revision`), so the lookup path built from one
  became `/{pid}/system/handler//{pid}/system/revision`; **all 24 lookups missed, the drift list came
  back empty, and the assertion *"no handler disagrees with itself"* was satisfied by a reader that
  had read nothing.** Where the first instance reported the subject **broken**, this one reported it
  **clean** — the same defect, and the second is worse, because a false red gets investigated and a
  false green gets quoted.
  ⇒ **the generalization, which the first instance did not state:** a measurement whose green means
  *"I found no instances"* must **print the population it examined**, and where two populations can
  be derived independently it must **join them and report both one-sided sets** rather than keying
  one off the other. The rewrite reports *registered-not-advertised* and *advertised-not-registered*
  separately — and those two cells exposed a whole third class of the defect
  (`system/content` dispatched bare, advertised as `system/content/*`) that the op comparison alone
  could never have seen.
  *Enforcement (second instance):* `composition::tests::the_registry_advertises_what_every_handler_declares`
  asserts `!advertised.is_empty()` with the message *"the join is broken again, not the kernel"*,
  asserts the known drift still **reproduces** (so a broken reader cannot pass the
  nothing-unexpected arm), and `eprintln!`s `dispatchable=` / `advertised=` on every run.
  [`src/probes/revision_probe.rs`, `tests/e2e_worker.rs`, `src/adapters/entity/composition.rs`,
  `src-tauri/tests/backend_composition.rs`, `B-85`, `B-98`, `K-20`, `K-21`]

- **AP86 — A FIXTURE THAT ADDS DATA MOVES EVERY COMPUTED DEFAULT AFTER IT, NOT JUST ITS OWN
  TEST.** `B-91` needed a workspace with a nested path so a browser gate could press a folder row,
  and the seeding was hung off the Files window's constructor. The Files window, with no persisted
  choice, cold-opens on **the first non-empty place** — and `Place::ALL` puts `Workspace` fourth.
  Every other Files gate had been asserting against a profile where **every** place is empty, so
  that fallback had always reached its `unwrap_or(MyFiles)`. Two seeded files later,
  `a_file_from_this_device_is_kept_in_my_files_and_shared_only_on_purpose` failed on its **first**
  assertion, in a suite that shares one browser session across tests.
  ⚠ **The fixture was right and the seeding POINT was wrong.** `ensure_demo_release` already
  carries *"a fixture must not change what the phase before it asserts"*; this is the same rule
  from the direction that note does not mention — **not what runs before it, but every cold boot
  after it**, including in other tests, because durable state and computed defaults both outlive
  the test that created them.
  ⇒ the rule: **a fixture that adds rows is opt-in at the navigation that needs it**
  (`?demo_workspace`, `?remote_fixture`'s shape), and the question to ask is not *"does my test
  pass"* but *"what does any surface COMPUTE from how much data exists?"* A first-non-empty
  fallback, a default selection, an empty-state branch and a count badge are all that kind of
  surface.
  *Enforcement:* `views::games::ensure_demo_workspace` returns early unless `?demo_workspace` is in
  the query string, and is `cfg(all(feature = "demo-apps", target_arch = "wasm32"))` so it does not
  exist in a release build · the e2e that needs it carries the flag in its own URL and says why at
  the call site.
  *Per-diff question:* **does this fixture change how MUCH data a profile has? Then list the
  surfaces that branch on emptiness or pick a default from presence, and check each — a green test
  of your own proves nothing about the boot after it.**
  [`src/shell/views/games/mod.rs`, `src/shell/views/files/mod.rs`, `tests/e2e_worker.rs`, `B-91`]

- **AP87 — A ONE-SENTENCE QUESTION WITH TWO LIVE HYPOTHESES IN IT GETS ANSWERED AS THE WRONG ONE,
  AND ROUTING IT MAKES IT SOMEBODY ELSE'S.** `AP85` caught that our revision probe's `list`-based
  count was blind and kept both readings side by side — correct, and not enough. The packet then
  asked `entity-core-rust`: *"is `List` meant to be blind to `system/revision/` on the Worker
  arm?"* That sentence carries **two** hypotheses: **H1** the subtree is unreachable on that arm,
  **H2** entries with no hash **of their own** are dropped, so a prefix whose immediate children are
  *directory-shaped* reads empty. H1 is a question about their extension. **H2 is a defect in our
  own `bindings/wasm-worker-host`.** We sent the question without separating them, and the framing
  put a defect of ours on a sibling seat's tracker.
  ⭐ **They are separated by ONE extra reading, and it is cheap:** a `List` of `…/{ph}/`, where
  `config` and `head` *are* leaf bindings. It returns **1 on the Worker arm** while its parent
  returns **0** ⇒ H1 falsified, in the run that was already being made.
  ⛔⛔ **And the half that is worse than the misrouting: we had the answer written down.**
  `src/adapters/storage/peer_supersession.rs`' module note, 2026-09-22 (`8cfc35f8`) — *"the async one returns
  immediate children only, and directory entries are structurally unrepresentable across the worker
  boundary, so they are dropped before a caller could recurse. Either way a sweep silently misses
  entries on one arm"* — the mechanism, the correct boundary and the consequence, **45 days before
  the probe called it the kernel's.** It was unfindable in practice because it lives in a module
  nobody opens when they are working on revision. ⚠ **This is not a knowledge gap; it is a
  discovery failure**, and the fix for it is not *write it down*, which we did.
  ⇒ the rule, in two halves: **(1) before a finding leaves this tree, enumerate the hypotheses the
  sentence admits and name the reading that separates them** — a packet is a claim about *whose*
  defect it is, and the arm-split means *ours* and *theirs* are routinely both consistent with the
  measurement. **(2) An observation about a cross-arm boundary belongs in the area memory file, not
  only at the call site that earned it** — a module note is a correct home for *why this call site is
  right* and the wrong home for *what this boundary does*.
  ⚠ **The converse matters:** this does **not** say hold findings until certain. `K-19` went out on
  the same batch, was a real defect of theirs, and the spec settled it. The rule is to name the
  alternative, not to wait.
  *Enforcement:* the probe's `revision/{ph} (K-20 discriminator)` reading is committed with the
  hypothesis pair written at the site, and it records entry **paths** on both arms rather than a
  count, so the arms returning different *shapes* is visible (which `AP85`'s count could not
  show) · `docs/agents/memory/peers-arms-and-storage.md` carries the boundary fact, which is where
  a revision session would look · `B-94` is the standing census for the class.
  *Per-diff question:* **if this diff routes a finding to another seat, write the sentence of the
  ask and list every hypothesis it admits. Is at least one of them a defect of OURS? Then the
  reading that separates them runs before the packet goes.**
  [`src/probes/revision_probe.rs`, `bindings/wasm-worker-host` (theirs, ours to fix),
  `src/adapters/storage/peer_supersession.rs`, `src/shell/windowing/window_index.rs`, `B-93`, `B-94`, `K-20`/`KC-3`]

- **AP88 — A RULE ABOUT HOW A VALUE IS *PARTITIONED* IS INVISIBLE TO EVERY ASSERTION ABOUT THE
  VALUE'S *CONTENTS*, so the gate passes on the defect it was written for.** ⛔ **Two instances in
  one session (2026-11-09), which is why it is ratified rather than left a candidate**, and in both
  the gate's own doc comment explained why it was asserting the wrong thing:
  - `Share::grant` returned **one** `GrantEntry` naming **two** handlers. The §3 advertisement
    filter tests each entry against **one** advertised entry
    (`advertised.iter().any(|a| grant_axes_subset(entry, a, …))`, one advertised entry per
    registered handler), so a two-handler entry is a subset of neither and is **dropped wholesale.**
    Every share this product ever authored authorized nothing. The gate was
    `a_grant_is_read_only_and_names_both_handlers`, asserting
    `handlers.include.contains("system/tree")` **and** `contains("system/content")` — **it asserted
    precisely the broken shape.** The rule was *one entry per handler*; the fact lived in **how many
    entries there were**, and nothing looked at that.
  - `display_fingerprint` showed **8** of R12's 16 hex characters — 32 bits on an
    anti-impersonation distinguisher (`A-115`). The gate asserted `fp.len() == 8` **and**
    `r12.starts_with(&fp)`, documented as *"asserted as a prefix so nobody reads this as the storage
    key"* — and **a prefix assertion is satisfied by every truncation there is**, a 4-character one
    included.
  ⭐ **Why it is its own entry and not `AP82`'s second instance:** `AP82` is *one fact spread over N
  fields* — the cure is to take the fact. This is *one rule about N containers* (or N characters, or
  N bits) — the cure is to **assert the quantity and name what it buys in the message.**
  `every_grant_entry_is_covered_by_a_single_handler_advertisement` asserts
  `g.handlers.include.len() == 1` and then runs the real filter
  (`entity_capability::advertisement_covers`) over each entry;
  `the_display_fingerprint_shows_all_64_bits_of_r12s_digest` asserts `fp.len() == 16` with
  *"16 hex characters = 64 bits. 8 would be 32, forgeable in hours"* in the message, so the next
  reader prices it instead of reformatting it.
  ⚠ **The tell, in both:** a doc comment explaining *why the assertion is shaped the way it is*
  while the shape was the bug. **A gate that has to explain itself is one to re-read against what it
  is supposed to make impossible.**
  *Per-diff question:* **does this diff carry a rule about a COUNT — of entries, fields, characters,
  bits, containers? Then assert the count, and put what it buys in the failure message.**
  [`src/domain/share.rs`, `src/domain/apps/sources.rs`, `A-115`, `K-24`, `B-101`]

- **AP89 — A DOC COMMENT IS AN ENFORCEMENT POINT WITH NO COMPILER: a sentence recording a deferral
  outlives the deferral, and the next session plans from the sentence.** ⛔ **It cost a whole
  session's planning (2026-11-09 → corrected 2026-11-10).** `share::author_policy`'s doc said *"That
  is the next slice, and it is why this function is reachable only from tests today"* — and
  `ShareSync`, the watch-driven reconcile it names as the next slice, is **forty lines below it in
  the same file**, is held by `app.rs` for the app's lifetime, and has authored policy **every
  frame** since `98f88558` (2026-08-24). The sentence was false the day it was written: the author
  wrote the deferral and the discharge in one pass and left the first paragraph standing.
  - The propagation is the interesting half: `peers.rs::author_offer_policy` quoted the sentence
    verbatim into a second file, `HANDOFF-2026-11-09-a` quoted `peers.rs`, `B-101` was opened on the
    handoff, and the next session planned *"nothing in this product authors a capability"* as the
    front of its queue. **Four documents, one unread forty-line scroll.** `D12` exists for exactly
    this and was not applied *because the summary was in the source file*, which reads as canonical.
  - ⭐ **Why it is its own entry and not `AP77`'s instance:** `AP77` is a *check* keyed on an
    identifier that moved. This is **prose** keyed on a state of the world that moved — and prose
    has no gate, no grep and no compiler. The only mechanism is the diff.
  - ⚠ **The tell:** a doc comment that says what the code *does not yet do*. A sentence in the
    present tense about absence has a lifetime, and nothing measures it. The cure is not to stop
    writing them — they carry the reasoning that makes a deferral re-derivable — it is that
    **discharging a deferral includes deleting the sentence that recorded it, and saying in the
    commit that it was deleted.**
  *Per-diff question:* **does this diff do something a comment, a doc or a `BACKLOG` row says is not
  done? Then that text is part of the diff — grep the phrase, not the symbol.**
  [`src/domain/share.rs`, `src/adapters/entity/peers.rs`, `B-101`, `B-102`]

- **AP90 — A KNOB WHOSE ONLY CONSUMER IS A CONTAINER, AND WHOSE ONLY LAUNCHER DOES NOT FORWARD
  IT, IS A KNOB THAT DOES NOT EXIST — and the posture it names has never been run.** ⛔ **It held
  the enforcement cutover for four months** (`B-107`, found 2026-11-10). `src-tauri` reads six
  runtime knobs from the environment; `make tauri-run` is the only containerized way to run the
  desktop; **`podman run` forwarded none of them.** The most load-bearing was
  `ENTITY_BROWSER_ENFORCE`, named in 20 documents as *the* way to run the enforced desktop and
  named in the comment that deferred the cutover *"until the enforced flow is solid end-to-end"*
  — so the flow that had to be proven solid could not be started.
  - ⭐ **Why it is invisible:** every half is individually correct. The code reads the variable.
    The documents name the variable. The target launches the app. Nothing is wrong *in a file* —
    the defect is in the seam between a process boundary and a documented affordance, and the
    only reader who crosses that seam is somebody actually running the thing.
  - ⚠ **It is NOT `AP79`** (*a pure decision inside an arm `cfg` that no native gate covers*).
    That is code a test cannot reach. This is code a **person** cannot reach: the unit test of
    the decision function passes, the variable parses, and the posture still never runs.
  - ⚠ **And the failure is silent in the safe-looking direction.** An unforwarded knob reads as
    *"I ran it and nothing changed"*, which is indistinguishable from *"the knob does nothing"* —
    so the natural conclusion is that the posture was tried, not that it was never applied.
  *Per-diff question:* **does this diff add an `env::var` to code that only ever runs inside a
  container? Then the launcher forwards it in the same diff, or the knob is decorative.**
  [`src-tauri/src/lib.rs`, `Makefile` `TAURI_RUN_ENV`, `B-107`]

- **AP91 — A SAFETY PREDICATE BORROWED FROM A NEIGHBOURING DOMAIN IS STRICTER THAN THE KERNEL'S,
  AND OVER-REFUSING BREAKS REPLICATION AT THE SEAM EXACTLY AS UNDER-REFUSING DOES.** ⛔ **Caught by
  a gate on the day it was written** (`B-106` step 1, 2026-11-10) — and it would have shipped a
  Files window that refused `my notes.txt`.
  `APP-CONVENTION-FILES` F-4 makes a person's file name NFC and byte-compared, so the NFC half was
  taken from `entity-registry`'s `normalize_name` — the seat that already implements
  `EXTENSION-REGISTRY` §6.3's identical rule, which is right (`C15`: a second spelling of a Unicode
  normalization is drift with another implementation's bytes on the far end). **The mistake was
  taking its `validate_name_safety` with it.** §6.3 refuses `U+0000–U+0020`, i.e. **SPACE**, because
  a registry name is typed by a person and resolved as one token; §1.4 — *the* path rule, through
  its one predicate `entity_entity::path_rules_hold` — refuses **C0 and DEL only** and says in as
  many words that *"SPACE is admitted; it is a naming character."*
  - ⭐ **The direction is the point, and it is `D-16`'s own argument pointing the other way.** The
    kernel's comment records three sites in that tree refusing `a\u{85}b` on a `char::is_control`
    and so refusing a path the cohort stores — *"a replication break at the seam."* Over-refusing
    does the same damage as under-refusing, and it is harder to see: nothing fails, a conformant
    counterpart's folder simply cannot be held here.
  - ⚠ **Why borrowing is still right.** Do not read this as *write your own*. The NFC half **is**
    theirs and stays theirs. What has to be checked is the predicate's **subject**: a neighbouring
    domain's name is not this domain's name, and a safety floor is scoped to the question it was
    written for.
  - ⚠ The tell: a validator whose doc comment names a different noun than the one you are
    validating (*a local-name*, *a registry name*, *a handler pattern*) — and a test that asserts
    the refusals without asserting the **admissions**. The gate that caught it listed `" "` as
    refused and `"my folder"` as accepted in the same breath, which is what made it a contradiction
    a run could find.
  *Per-diff question:* **is this validator's subject the same noun as mine, and does the kernel
  already have one predicate for it? Then assert what it ADMITS, not only what it refuses.**
  [`src/domain/files/person_files.rs::normalize_segment`, `entity_entity::path_rules_hold`, `B-106`]

- **AP92 — A SURFACE THAT DRIVES THE POLL IT READS FROM IS CORRECT ONLY WHILE SOMEBODY IS LOOKING
  AT IT.** ⛔ **It made a refused device invisible on every enforced desktop** (`B-107` step 3,
  measured 2026-11-10, the day the enforcement flip landed).
  The Authorizations card was the only surface that read the pending-device list, and the re-read
  it is built on was fired **from that window's own `render_dom`** (`due_for_auth_refresh`, called
  there and nowhere else). The cold boot opens *Apps / Entity Native Apps / Apps* — System Overview
  is not in the set. So with enforcement on: a device connects, is refused, and **the person is
  never told**, because the question *is anybody waiting* was only asked by the window that answers
  it.
  - ⭐ **Why it reads as correct.** Render-driven polling is the right shape for *data this window
    displays* — it is cheap, it stops when the window closes, and it needs no lifecycle. It is
    wrong the moment the answer is **something a person needs even when they are not asking**: a
    waiting device, an expiring lease, a failing backup. Those are not window data; they are facts
    about the system that a window happens to be able to show.
  - ⚠ **It is NOT `D27`**, which is the adjacent trap and was *also* live here. D27 is *who
    subscribed the prefix I am reading* — and the fix for this one has to satisfy it separately:
    the app-lifetime watcher holds its own `WindowWatch` on the backend-auth prefix, or a banner
    that leaned on System Overview's subscription would appear exactly when the window a person has
    not opened is open. **Two independent couplings to the same closed window.**
  - ⚠ **And the replacement must DELETE the old driver**, not sit beside it: two throttles over one
    read is twice the remote reads and a cadence nobody can predict. `due_for_auth_refresh` and its
    two constants are gone from the window's model.
  - ✅ **Measured after the fix, which is what makes this an entry rather than an opinion:**
    `make tauri-run`, no System Overview window opened, 8m17s — **126 inbound reads, all 200**
    (63 refreshes × 2 reads, 7.9 s apart against `REFRESH_MS_IDLE` = 8 000). Before the change the
    same run would have been **zero**.
  *Per-diff question:* **would this poll still have to run with this window closed? Then it does
  not belong in the render — and its reader owes D27 a subscription of its own.**
  [`src/adapters/desktop/device_authorizations.rs`, `src/shell/views/system_overview/{mod,model}.rs`, `src/shell/app/mod.rs`, `B-107`]

- **AP93 — A GRANT'S RESOURCE LIST HAS TO BE DERIVED FROM ITS SUBJECT. A CONSTANT IS CORRECT
  UNTIL THERE ARE TWO SUBJECTS — AND A PARTIAL GRANT FAILS ON THE SECOND HALF OF A TWO-STEP
  READ, WHERE IT READS AS CORRUPTION RATHER THAN AS PERMISSION.** ⛔ **Caught by a gate on the
  day the second subject arrived** (`B-9`/`B-106`, 2026-11-10).
  `share::Share::grants` named `/{owner}/system/content/{NAMESPACE}` with `NAMESPACE` a module
  constant — `file_offer::NAMESPACE`, *"files"*, where an **offer's** bytes are ingested. Correct
  for every subject that existed when it was written (a file offer, the offer list, a
  conversation, a site, the feed). Then a **folder** share arrived, and one of the person's
  folders keeps its bytes in `person_files::NAMESPACE`, *"user-files"*.
  - ⭐⭐ **The symptom is the entry.** A folder share with the old grant **lists perfectly**: the
    counterpart reads the prefix, decodes every `app/files/file` record, sees names and sizes —
    and then takes **403 on every byte**. *"It is shared and none of it opens"* reads as a
    corrupted folder, a broken peer, or a bug in content addressing. It does not read as *a grant
    one resource short*, which is what it is. **A read in two steps can be authorized for the
    first and not the second, and the second failure does not look like a permission.**
  - ⚠ **Found by writing the gate, not by a failing read**, and that is the reusable half: no
    gate pulled bytes over a folder share, so nothing was red. The gate that found it asserts the
    grant's **resources**, and the one that proves the fix asserts the records and the bytes
    **separately** — falsified by reverting the constant, which greens the listing and reds every
    byte with `403`.
  - ⚠ **A namespace is not an access boundary** (`system/content:get` serves by hash) — and that
    sentence is what makes this easy to get wrong. It is true, and it is about *who can read what
    they already know the hash of*; the namespace is still the **resource a grant names**, so
    naming the wrong one authorizes nothing the share is about.
  - ⚠ **And a second trap in the gate itself:** `"user-files".ends_with("files")` is **true**, so
    the first version of the assertion passed for the very swap it was written for. Compare whole
    resources, never a suffix of a name that is a suffix of another name.
  *Per-diff question:* **does this grant name a constant that is really a property of what is
  being shared? Then derive it — and gate the LAST step of the read, not the first.**
  [`src/domain/share.rs::content_namespace`, `src/domain/files/person_files.rs` two-peer gate, `B-9`, `B-106`]

- **AP94 — *END TO END* SOURCED FROM A GATE IS A CLAIM ABOUT THE MODULE, NOT THE PRODUCT. A
  TWO-PEER GATE CAN PASS WHILE THERE IS NOWHERE A PERSON COULD STAND — AND THE GATE IS THE THING
  THAT GETS REPORTED.** ⛔ **Found by auditing our own handoff one day after writing it**
  (`B-113`, 2026-11-10).
  `HANDOFF-2026-11-10-b` §3 reported *"a peer READS a shared folder — files and bytes, end to
  end"*, with a two-peer gate that runs the product's act, the product's reconcile and the
  product's reader, **falsified in both directions.** All of that is true. And
  `person_files::read_peer_folder` / `read_peer_file_bytes` are called **from nothing but that
  gate**: a person who is shared a folder has no surface anywhere in this app that shows it. The
  *authoring* half has one; the receiving half has a function, a test, and no place to stand.
  - ⭐⭐ **The falsifier is one grep, and it is not a grep of the test.**
    `grep -rn '<entry point>' --include=*.rs . --exclude-dir=target` and read **who calls it
    outside its own module.** Zero non-test callers ⇒ whatever was built, *end to end* is not what
    it is. Cheap enough to run before writing the sentence, which is the whole point.
  - ⚠ **This is `AP83` one step out.** There, a surface that COUNTS and a surface that SHOWS
    disagree. Here a **gate** and a **product** disagree — and the gate is the artefact a handoff
    quotes, so the disagreement is invisible in exactly the document meant to report state.
  - ⚠ **It is not an argument against module-level gates**, which found three real defects the
    same day. It is an argument about the **sentence**: a gate licenses *the mechanism works
    across two peers*, never *a person can do this*.
  - ⭐ **And the reporting lesson underneath it:** the increments were reported against the
    **rules** (F-1…F-11 built and gated) while the operator was asking which of the **scenarios**
    works (arch's `S1`–`S11`). Both ladders are real; only one answers *can somebody use it*.
    Report the scenario ladder, and name the rule work as what pays for it.
  *Per-diff question:* **the words *end to end*, *a person can now*, *the product does* — which
  non-test caller makes that true? Name the file. If the answer is the gate, the claim is about
  the module.**
  [`src/domain/files/person_files.rs`, `HANDOFF-2026-11-10-b` §3, `CHECKPOINT-2026-11-10-c` §6, `B-113`]

> ⭐ **A third shape keeps arriving beside these two and is NOT yet an anti-pattern — recorded as a
> candidate so the next instance promotes it rather than re-deriving it: the intersection of a
> vendor's two deliveries is a surface, and nobody owns it.** Four instances now, all in the app
> frame's policy: the desktop shell silently revoking **six** capabilities the floor grants
> (2026-11-01) · `frame-src` present on the desktop and absent in the browser, so one delivery was
> exfiltration-capable and the other was not (`AP76`, above) · a shipped worker needing a
> per-release origin, which is a registered scheme on the desktop and a wildcard subdomain in the
> browser (`A-114`, `B-73`) · and `local/files`, which the desktop backend could host today and the
> WASM target cannot compile (`B-75`). ⚠ **Each was found by comparing two files no compiler reads
> together.** The candidate rule is *when two deliveries of one product configure the same
> mechanism, assert they are EQUAL and let a difference be a deliberate, reasoned change* — which is
> what `both_deliveries_agree_on_the_frame_navigation_boundary` now does for one directive. It is
> **applied, not claimed to generalize**, per the promotion ladder.

---

- **AP95 — `Closure::once_into_js` ON AN EVENT THAT CAN FIRE MORE THAN ONCE. The second call throws,
  the double destroy corrupts the closure table, and the heap goes after it.** ⛔ **Found under a
  real full disk** (`B-153` P0.5, 2026-11-15, `make save-full-probe`). `entity_store::idb::await_txn`
  set the transaction's `onerror` with a once-closure, on the reading that *a transaction errors
  once*. It does not: **every failed request's `error` event bubbles to its transaction**, and one
  flush carries ~85 puts. Measured: ~11 *"uncaught error (post-start, ignored)"* per full-disk run,
  each `closure invoked recursively or after being dropped`, then `__wbindgen_destroy_closure`
  *index out of bounds*, and in 2 of 5 runs the next `malloc` trapped *index out of bounds* inside
  `dlmalloc` and the instance died with ~15 000 traps. Rewritten (`TxnHandlers`): `error` only
  RECORDS the first cause and may fire any number of times; exactly one of `complete` / `abort`
  settles; a `Drop` guard takes all three handlers off the transaction before the closures go.
  Neutered back to the once-closures, the gate reds with **4 242 errors thrown**.
  - ⭐ **The test before writing `once_into_js`: name the spec sentence that says this event fires
    at most once.** `success`/`error` on one request: yes. `error` on a transaction, `message` on a
    port, `icecandidate`, `close` on anything that can be reopened: no.
  - ⚠ **The never-fired siblings leak** — `once_into_js` frees only on its call, so of
    `complete`/`error`/`abort` two leaked per flush, for the life of the tab. `await_request` and
    `open_db` still do this (boot-time, bounded); recorded in `PLAN-2026-11-15-a` for the P2 rewrite.
  - **The third closure-lifetime defect in core's wasm code in two days, each a different shape**
    (`0b3187c` a handler on a pc outliving its session, `feb0d09` a port's `onmessage` outliving its
    reader). D12 is the discipline; this is its catalog entry. **Enforcement:** the save gate's
    *nothing thrown while saving failed* row.

- **AP96 — A READER WHOSE `None` CHANGES MEANING TURNS EVERY WRITER THAT TRUSTED IT INTO A LIVE
  DEFECT. Fix the writers in the same change as the reader, or the reader's flip ships them.**
  `b0cadeb1` (11-18) made the Direct arm's synchronous `get_entity` answer *loading* as `None`, and
  core step 5 (e) (11-19) made every body cold after a boot. `MEASUREMENT-2026-11-18-b` had already
  named **24 writers** that take that `None` for *absent* and write a default, or the whole value,
  back, and `B-161` said *fix them first*. Neither change waited. Measured on 11-19 (e):
  - a feed the person made private **re-published** on their first post after a reload;
  - `ShareSync` authoring from a partial share set, which **revokes** the unread shares' grants;
  - one Settings click **resetting every setting**;
  - a Files delete **emptying the root folder**;
  - the boot reading *restore windows: off* as *on* about **1 boot in 8** on Direct (`B-171`,
    traced: 2 of 16 boots answered `"loading"`, and exactly those went red).

  The 11-19 (c) cold-body audit fixed the READERS that drew it wrong (`closure_held`, the site
  overlay, `cat`) and reported *audited and clean* over one-poll reads and Worker writes. That was
  true of what it read and silent about the writers: `AP77`'s population, not derived.
  - ⭐ **The test, at the reader's change:** grep every caller that WRITES on the answer. The
    question is not *does it draw right*, it is *does it write on the new `None`*.
  - **The fix shape:** `Peers::read_for_write` → `WriteBase::{Here, Absent, NotYet}`. On `NotYet`,
    write nothing: a skipped pass leaves the authored state standing, and a refused click redraws
    one frame later. Presence questions ask `has_entity` (the index). A boot read that decides
    something is **awaited** (`get_entity_async`).
  - **Enforcement, today:** the rows `a_held_body_not_read_yet_is_not_absent_to_a_writer`,
    `the_policy_is_never_authored_from_a_share_set_still_being_read`,
    `a_marker_still_being_read_is_not_a_default_never_applied`,
    `a_setter_never_writes_the_defaults_over_a_record_still_being_read`,
    `a_mutator_never_writes_the_defaults_over_a_config_still_being_read` (each red against the old
    code, over `writer_handle::tests::WaitsOnceStore`), and the B-171 e2e pair.
  - ✅ **The lint for a NEW writer, 2026-11-19 (f): `tools/write-over-read-lint.py`** in `make lint`,
    baseline-ratcheted. Per function outside `#[cfg(test)]`: a synchronous `get_entity(` defaulted or
    presence-tested in one statement, in a function that writes, **or a call to a helper that hands
    back such a read** (most of B-161's writers defaulted in a helper). Measured over B-161's own
    history: **14 sites before the fix, 7 after**. ⚠ A heuristic: it does not see a `match`-shaped
    read or a helper two calls away, so review still owns those; and a flagged site is a *candidate*,
    not a defect (D27's converse).
  - **Second shape of one failure** (the 11-19 readers, these writers): ✅ **ratified 2026-11-20 as the
    D27 amendment** (*nothing is written on an answer the reader could not establish*), with this
    entry as its second shape.

## 6. Naming, decision, and "what stays"

**Naming discipline.** OS/web-platform vocabulary is now the working language,
so that "the WindowWatch unsubscribes on close" reads as a *kernel invariant*,
not a coding suggestion. Canonical terms: **kernel** = the `system/*`
substrate extensions; **the two heaps** = WASM linear memory ‖ JS GC heap;
**the frame contract** = the rAF loop; **the wire** = structured clone /
transferables; **arm** = Direct vs Worker SDK; **posture / deployment
profile** = the shipped access-control shape; **capability / namespace /
probe point** as in the canon.

**Decision discipline.** When a structural choice presents, the question is
**"what's right?", not "what's cheaper-but-compromised?"** — where *right*
means consistent with the layer's contract. **A choice that crosses a layer
boundary without a named interface is wrong even if it is locally cheaper. A
foundation fix that repairs a layer boundary is worth weeks; a feature that
papers over one is not worth a session.** (This is the user's "move slow to
move fast.")

**Doc discipline.** This charter is the lens; the MODEL doc is ground truth
for substrate behavior; the HARDENING-DAG is the navigation surface. When a
new doc lands it cites which layer it addresses and which disciplines it
engages.

**What stays as it is — the reframe is NOT a refactor license.** These are
already correct in the OS-discipline sense; the reframe names *why*, the
what/where stay (`[[feedback_reuse_before_abstraction]]`):

- **Entity-backed window state** — the tree IS the data model; window structs
  hold only `window_id` + `peer_id`. *The Plan-9 "everything is in the
  namespace" discipline.* Keep.
- **Subscription-driven reactivity (WindowWatch), no hashing** — render is a
  pure function of subscribed state. *The Elm/React reconciliation discipline.*
  Keep; do not reintroduce `compute_legacy_hash`.
- **`DomCtx` closure management** — the two-heap discipline already encoded as
  helpers. Keep.
- **The multi-SDK router / per-peer arm** — mixed Direct+Worker is *normal*,
  not exotic; the router is the right model. Keep; harden the arm-split footgun
  (D15), don't remove the router.
- **App-tier `WriterHandle` writers** — clonable, no per-writer arm branching
  (`[[feedback_app_tier_writers_both_arms]]`). Keep.
- **`app_paths` namespace ownership + the L0/L1 boundary visibility** — app
  conventions stay in the app, never in `entity-sdk`. Keep.
- **The transport stack** (`MultiConnector` / `xworker` / `ws` / `memory`) —
  the 1:N dispatch+lifecycle work is sound. Keep.

**What we are explicitly NOT deciding now** (prevents scope creep): WebRTC and
peer discovery (unbuilt — *correctly* absent, not a gap); the *default*
deployment posture for the lead release (the startup **surface** —
chrome / window / site — plus the granular `site_mode`/`peer_creation_enabled`
ARE the E1 config mechanism, not a v1 architecture fork: the system peer always
exists; the surface + posture differ in what's exposed and whether the overlay
is forced. The old opaque `full`/`site`/`strict-site` *profile* presets were
removed — set the surface directly);
Site Mode P2 overlay (deferred until stable ground); wholesale L5-signal →
kernel-subscription migration (in-process coordination stays as-is; only
tree-derived reactivity is already migrated).

---

## 7. Adoption → enforcement → audit → maintenance

**Adoption.** Disciplines are promoted on bug-evidence (D12–D16 each cite a
shipped incident). This charter is ratified in the "standards & disciplines"
step (HARDENING-DAG node A1); until then it is *proposed*. New disciplines
land as **Pending** first.

**Enforcement (per-diff / per-PR).** The nine review questions run on every
change. Forcing functions are explicit per discipline (D12 grep, D13 e2e
`count_panics`, D15 caller grep, AP9 PR-time call-site review). Gate tests
encode disciplines as tests (a test that asserts a cleanup primitive is wired
*from production teardown*, not just works in isolation; cross-reload canaries;
a paired Direct/Worker arm harness — handoff §5).

**Audit.** Periodic whole-system, spec-grounded passes
(`[[feedback_architectural_review_altitude]]`), distinct from build sessions,
producing dated docs. Each opens with a D11 inventory boundary and prefers
**real-store / real-mode evidence first** (D10). The drift-audit shape: one
table row per check (`# | Check | PASS/PARTIAL/DRIFT/DEFERRED | Notes`), each
PASS *demonstrated* (quoted code or empty-grep), closed with a tally + an
open-thread tracker where **no finding is an orphan** (fixed / filed-upstream /
deferred-with-named-trigger / promoted-to-roadmap).

**Maintenance.** When a node lands → update the DAG + state; when a charter
discipline is added → update this doc + the AGENTS.md inline; when a new
gotcha surfaces → update the MODEL doc (single source — never fork an
explanation into a recipe). The structural shape (sandwich, disciplines,
review questions, anti-patterns) holds across refreshes.

**Session priming** (the "READ FIRST every session" ritual): AGENTS.md (always
loaded) → this charter (the anchor) → the MODEL doc (substrate ground truth) →
the latest handoff (carries the per-session discipline scorecard) → the
HARDENING-DAG (pick a route). The PARITY-MATRIX re-read at session start stays
(`[[project_parity_matrix]]`).

---

## 8. Bottom line

We inherit eleven disciplines because we are an entity-OS application, and we
earn five more because we are a **browser/WASM** application — and all five of
those were paid for in real bugs already in this tree. The charter's job is to
make those bugs un-shippable a second time: name the substrate, name the
contract each layer owes, turn each into a question we ask every diff. The
flagship gets built on this or it gets built on a pile.
