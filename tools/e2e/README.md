# E2E browser test workflow

`tests/e2e_worker.rs` drives the real wasm-worker build in a headless
Firefox (Podman + Selenium-standalone), booting the app in **Worker
mode** (`?worker=1`) and walking a multi-phase flow: window spawn, KB
create → reload → persistence, backend Memory/OPFS peer create +
classification + delete/OPFS-tombstone cleanup, reload-survival, etc.
It asserts no panics and makes per-phase assertions, printing the full
captured browser console under `--nocapture`.

No host-side binaries installed — Podman pulls a pinned image.

## One-time setup

```bash
# Pull the pinned Selenium-standalone-firefox image (~600MB).
podman pull docker.io/selenium/standalone-firefox:149.0.2-geckodriver-0.36.0-20260404
```

The image tag (Firefox version + date stamp) is pinned in
`tests/e2e_worker.rs`. To upgrade, change it in both this README and
the test file.

## Running

```bash
make e2e-grid              # a FRESH, correctly-configured Selenium node on :4444
make e2e-worker            # build wasm + run the suite
make e2e-grid-down         # when done
```

**Use `make e2e-grid`; do not hand-roll the `podman run`.** The obvious
invocation inherits podman's default `/dev/shm` (512 MB), and Firefox renders
through shared memory: under that ceiling a content process dies mid-test and
whichever assertion happened to be running fails. That produces failures that
**move between unrelated subsystems and each pass when run alone** — read as
product-side flakiness on this box for weeks (unfiltered: 41/24, 63/2, 64/1;
after: 65/0, 64/1, 65/0, with the residual a single real gate defect). Selenium's
own image documentation calls `--shm-size=2g` a requirement, not a tuning knob.
`e2e-grid` always **replaces** the node, so a run starts on a cold browser rather
than one that has been up for days.

**`make e2e-worker` refuses to run without `WEBDRIVER=` (2026-11-25).** The
default `:4444` is shared on this box and the suite reaps every session on the
grid it uses, so the grid is named on every run. Naming `:4444` is allowed.

A private grid, when you want isolation from another run:

```bash
make e2e-grid GRID_PORT=4455
make e2e-worker WEBDRIVER=http://localhost:4455
```

`GRID_PORT` moves **all three** ports — HTTP plus both ZeroMQ event-bus ports.
Moving only the HTTP one collides on the bus and the container dies with
`ZMQException: Address already in use`, which reads as a broken image.

`make e2e-worker` preflights the grid in ~2 s rather than after a wasted wasm
build. The preflight **reports** an occupied slot and proceeds — `setup()` reaps
stale sessions, so a slot left behind by a failing test is recoverable and
refusing would block the runs the reaper exists to rescue. Note the grid's
`ready` flag means *"a slot is free"*, not *"the hub is up"*: it reads `false`
while a run holds the single slot, which is why `e2e-grid` (fresh container) may
wait on it and the preflight may not.

**The Tauri phases run only with `E2E_DISPLAY=1` (2026-11-25)** and a display in
the environment. Headless is the default; a display alone no longer turns them on,
because on the operator's host that leg is a standing red (`memory/testing-and-the-gates`).

**With `E2E_DISPLAY=1`, first build the Tauri binary** — Phase 14 spawns
`./src-tauri/target/debug/entity-browser-tauri` for the ConnectPeer test and
**hard-errors** if it is missing (headless it self-skips instead, so this only
bites on a desktop). `make e2e-worker` does not build it:

```bash
make tauri                 # builds the binary Phase 14 needs (slow, one-time)
```

Without it the run dies at Phase 14 and **every later phase is silently never
exercised** — which is exactly how two stale assertions after it went unnoticed
for several commits. If you are changing anything the later phases cover, build
it.

**What the display gate may and may not cover.** Phases 14 and 15.6 are the
*only* ones that need a window server, and headless they self-skip loudly. Keep
it that way: on `2026-07-22` Phase 11 — the OPFS reload-persistence acceptance
test, and the page reload the phases after it assume — was found sitting inside
the `if let Some(tauri)` block, re-indented into it by the display-gating commit
(`d24ee12`). It had been silently skipped on every headless run since, so the
headless suite reported green while never exercising the one failure mode
Phase 11 exists to catch. It is back in the function body. When you gate
something on a display, gate the phase that needs the display and nothing else.

`make e2e-worker` builds the **default** wasm (`KB_DOCS_ROOT` unset →
**0 embedded docs**; do NOT set `KB_DOCS_ROOT` for the e2e — a large
embedded corpus floods the worker's OPFS on load and destabilises the
KB-persistence phases).

**Runtime: ~4.5 min** for the whole suite (measured `2026-07-22`, 13 tests,
266 s of test + ~7 s build on a warm cache). Most of that is the one
monolithic test; see Filtering below for how not to pay it.

## Filtering — don't run the whole suite to check one thing

The suite is 13 `#[tokio::test]`s. Twelve are independent (each does its own
`setup()`); the thirteenth, `worker_boots_and_opens_all_windows`, is a 53-phase
stateful chain and is most of the wall-clock.

```bash
make e2e-phases                     # list every test name and every phase label
make e2e-worker T=frontend_idb      # only tests whose name contains this  (~25 s)
make e2e-worker UNTIL=20            # run the monolith through Phase 20, then stop
make e2e-worker T=worker_boots UNTIL=2b   # combine  (~30 s)
make e2e-worker SKIP_BUILD=1        # reuse dist/, skip the trunk rebuild
```

- **`T=`** is cargo's own substring filter over test names. Fully sound — the
  twelve satellite tests share nothing but the port and the Selenium slot.
- **`UNTIL=`** takes a phase *label* (`2f.1`, `15.6`, `26.8` — the strings in
  `PHASE_ORDER` in `tests/e2e_worker.rs`) and stops the monolith once that phase
  is done. An unknown label fails loudly with the roster, never silently runs
  everything. Stopping early can only run *fewer* assertions, so it cannot turn
  a red green — and the stop line says how far it got (`37/53 phases ran`).
- **There is deliberately no `FROM=`.** Phases 1–17 share one browser session
  and every later phase re-navigates into state its predecessors built (spawned
  windows, created peers, persisted session config, published sites). Jumping
  into the middle would fail on absent prerequisites and read exactly like a
  regression. **If you want a surface runnable on its own, write it as its own
  `#[tokio::test]`** — that is what the twelve satellites are, and it is the
  preferred home for new coverage.
- **`SKIP_BUILD=1` is a dev shortcut, never a gate run.** It reuses whatever is
  in `dist/`; if that was built by `make wasm` it has no `demo-apps`, and
  Phase 2h.2 fails for that reason rather than a real one.

Before landing anything, run the suite unfiltered.

### Port: NOT 8081

The test starts its **own** `python3 -m http.server` on **port 8092**
(override with `E2E_HTTP_PORT`). This is deliberately *not* 8081 —
`make serve` uses 8480 (8081 is the operator's own port and nothing here binds it) for phone/manual testing, and the e2e is built
so the two can run **in parallel** without colliding. (Earlier docs
said 8081 / "don't run make serve in parallel" — no longer true.)

## Troubleshooting

- **`New session request timed out` (after a 300 s stall)** — a *leaked
  session*, and since `2026-07-22` the suite reaps it for you.

  The cause, for the record: every test calls `client.close()` on its success
  path, but an assertion failure — or a Ctrl-C, or an `UNTIL=` early exit —
  unwinds straight past it. The standalone image serves **one session at a
  time** and queues further requests for its `--session-timeout` (300 s), so
  the run *after* a failing run blocked five minutes and then died with an
  infra error that looks nothing like the real failure that caused it. That
  made "re-run to confirm the intermittent" cost ten minutes instead of one.

  `setup()` now calls `reap_stale_sessions()` on the way **in** (the only
  cleanup a panicking run cannot skip) and prints what it reaped. If you still
  see the stall, the grid itself is wedged:
  ```bash
  podman restart e2e-firefox
  # wait until ready:
  until curl -s -m2 localhost:4444/status | grep -q '"ready": *true'; do sleep 2; done
  ```

- **`connectionFailure` / "failed to connect to WebDriver at :4444"** — the
  container isn't running at all. Start it (see Running above).
- Capture full output to a file, **not** `| tail` — the panic line and
  per-phase `println!`s must survive for diagnosis.
- A failure deep in a later phase still means earlier phases passed —
  read the progress prints to see how far it got.

- **Known intermittent (pre-`2026-07-21`, unfixed):** the Phase-2 Site Editor
  `delete site` assertion occasionally reports `still_lists: true` even though
  the assertion now polls for 10 s. The delete itself measures ~160 ms when it
  works, and the failure reproduces on older commits, so it is not fallout from
  the i18n pass. Re-run to confirm before investigating anything else; the
  suspicion is a race in which site is selected when `Delete site` fires.

- **Second known intermittent (recorded `2026-07-22`, unfixed):** Phase 26.8's
  *"after delete the theme must leave every registry-driven dropdown"*. This is
  a **different failure from the Site Editor one above** and should not be
  filed under it — the observed status line read `Deleted "⁨e2e-neon⁩"`, so the
  right theme was deleted and the dropdown still listed it. That rules out the
  wrong-selection suspicion that covers the Site Editor case.

  Suspected mechanism, from reading the path (**not yet proven** — record what
  you see before assuming this):

  1. `user_themes::delete_theme` clears the main-thread registry
     *synchronously* (`theme_tokens::unregister_user_theme`) and then issues
     `peers.dispatch_remove` for the tree entity.
  2. The Worker-arm cache mirror is updated **from subscription events, not
     from write responses** (`wasm-worker-proxy` cache invariant 4), so
     immediately after `dispatch_remove` the mirror still holds the theme.
  3. `UserThemes::sync` re-derives the registry *from* `peers.tree_listing`
     over that mirror. If anything dirties the themes watch in the window
     between (1) and the removal event landing, sync **re-registers the theme
     it just deleted** — and the dropdown lists it again.

  `sync` reconciles both directions, so it should converge on the next event;
  what is not yet explained is why it sometimes fails to inside the 5 s poll.
  The cheap next diagnostic is the `registered=/removed=` counts already
  emitted by `sync`'s `tracing::info!("user themes synced from tree")` — a
  `registered=1` *after* the delete confirms resurrection. The
  `audit-worker-reads` cargo feature (`peers_worker::warn_if_unsubscribed`) is
  the break-glass lamp for the related "read a prefix nobody subscribed" case.

  Both intermittents are delete-reflection races and are **orthogonal to i18n** —
  neither asserts on translated text.

- **Matching localized text:** `t()`/`t_plural()` wrap every interpolated arg in
  Unicode bidi isolates (FSI `\u2066` … PDI `\u2069`). `sec.textContent` therefore
  contains invisible marks *between the number and its noun*, and a regex like
  `/\d+ peers/` will not match. Strip them first:
  `text.replace(/[\u2066-\u2069]/g, '')`. This silently broke the Peers-footer
  parse; see the comment at `read_sdk_count_script`.

## Visual / mobile verification (screenshots)

The same Selenium Firefox can be driven directly over the W3C
WebDriver HTTP API (curl + jq, no Rust compile) to **screenshot the
UI at any viewport** — used to verify responsive/mobile layout.
Recipe:

1. `make wasm` then serve `dist/` on a spare port (e.g. `python3 -m
   http.server 8099 --directory dist &`). `--network=host` means the
   container sees `localhost:8099`.
2. `POST /session` (firefox) → `POST /session/{id}/window/rect`
   `{"width":390,"height":844}` (Firefox-headless clamps innerWidth to
   ~500px min; still ≤768px so the mobile media query applies) →
   `POST /session/{id}/url {"url":"http://localhost:8099/?worker=1"}`.
3. Poll `POST /session/{id}/execute/sync` until
   `document.getElementById('dom-layer').shadowRoot` has
   `button.spawn-btn` (boot done). The app DOM lives in that shadow
   root.
4. `execute/sync` to click the `+ <WindowName>` spawn button, then to
   read `getBoundingClientRect` / `getComputedStyle` of the elements
   under test.
5. `GET /session/{id}/screenshot` → base64 → decode to a PNG and
   inspect it. `DELETE /session/{id}` when done.

This is the path for "does it actually look right on a phone" — not
just code-soundness. (Used to verify the Peers window
responsive fix at 390 vs 1280.)

### The desktop itself: `make desktop-press`

The recipe above drives the SPA in Firefox. **The desktop app and its B** are
driven by `make desktop-press` (`desktop-press/`): the real Tauri binary in
WebKit, on a display of its own and a private session bus, with B running
builds on the host's podman. `PRESS=build` presses **Build** on this
repository and follows it in the Builds window to the end; `PRESS=layout`
measures the Repositories window. **Run it before telling anyone a desktop
surface works** — 12-16 (j) found six defects this way that every native,
WASM and core-rust gate had passed (`run.sh`'s header says what each piece
is for).

## Architecture

```
┌─────────────────────┐         ┌───────────────────────────┐
│  cargo test         │ ←HTTP→  │  Selenium standalone      │
│  - fantoccini       │  :4444  │  Firefox + geckodriver    │
│  - tokio runtime    │  WebDr. │  (podman, --network=host) │
│  - spawns python3   │         │                           │
│    http.server :8092│         │                           │
└─────────────────────┘         └───────────────────────────┘
       │                                    │
       │ spawns                             │ navigates to
       ▼                                    ▼
┌─────────────────────┐         ┌───────────────────────────┐
│  python3 -m         │ ←HTTP→  │  http://localhost:8092/   │
│  http.server :8092  │         │  ?worker=1&log=trace      │
│  dir=dist           │         │  (trunk-built wasm)       │
└─────────────────────┘         └───────────────────────────┘
```

Console capture is client-side: `index.html` wraps `console.*` into
`window.__entity_browser_log`; the test reads it via `execute_script`.

## Image versions

Selenium tags `standalone-firefox` by **Firefox version + date**, not
Selenium version. Pinned default:
`docker.io/selenium/standalone-firefox:149.0.2-geckodriver-0.36.0-20260404`
(Firefox 149.0.2, geckodriver 0.36.0). The date stamp is
immutable. List current tags:

```bash
curl -s "https://registry.hub.docker.com/v2/repositories/selenium/standalone-firefox/tags?page_size=20&ordering=last_updated" \
    | python3 -m json.tool | grep '"name":'
```

Avoid `latest`/`nightly`/`beta` for reproducibility. For maximum
reproducibility pin by digest:
`podman image inspect <tag> --format '{{.Digest}}'` then use
`standalone-firefox@sha256:...`.

**Source:** https://github.com/SeleniumHQ/docker-selenium (Apache-2.0,
published to Docker Hub).

## Why this setup

- **Podman + Selenium image** — zero host install, pinned signed
  image, reproducible.
- **fantoccini, not Playwright** — Rust-only toolchain, no Node/npm;
  tests live alongside cargo tests.
- **`--network=host`** — simplest path for the container to reach the
  host http.server (weaker isolation; fine for one trusted dev image).
- **Client-side console capture** — dependency-light, works across
  WebDriver versions (W3C BiDi log API not broadly supported by
  fantoccini yet).
