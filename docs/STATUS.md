# entity-browser-rust — status

_Updated **2026-12-21**, for **0.12.0**. Upgrading from 0.11.0 is one way: a profile 0.12.0 opens
is converted once and cannot be opened by 0.11.0 again. Read the 0.12.0 section of
[`CHANGELOG.md`](../CHANGELOG.md) before upgrading._

This page says where the product is, what was measured and how, and what is open. It cites files,
symbols and measurements, not commits (see *Why there are no commit pins* below). Re-run a gate
before quoting its number; every number here is dated.

## Where it is

`entity-browser-rust` is the DOM-primary Rust/WASM **reference application** on the entity-core
substrate: a window manager and UI shell over the entity tree, rendered as HTML in the browser
and in a Tauri desktop WebView. It is an application built on the Rust reference implementation
and its SDK: one worked example, not a mandate.

Maturity is **research preview**: suitable for evaluation, not for a hardened production
deployment. HTML is the only render path.

**What a person can do in it.** Read published content sites. Run embedded HTML/JS apps,
installed as signed releases, and move files between them and the device. Connect to another
peer, chat, and transfer files. Follow publishers and read their feeds, each post checked against
its author's signature, and post to a feed of their own. Share a folder with a named person, or
keep one folder in sync across devices, the same folder on each, so that edits on any of them
reach the others. See every peer they have on one map (Peer Network), and give or take back full
access from Permissions. Chat one to one, in closed groups, or in a lobby shared with everyone
they connect to. Open a terminal on their own desktop computer, browse and build repositories
there, and find any command from a palette (Alt+K) or the User Guide. Arrange
windows into desks. Publish a site, a set of apps, a feed and a name registry, each under one
signed root.

**What a deployer can do.** Declare a deployment's posture in `/entity-deployment.json`, and have
it apply to returning visitors as well as new ones. Publish byte-reproducible trees with a pinned
clock, and run a static name registry that issues and revokes bindings (`entity-browser registry`).

## Gate state

**For 0.12.0, measured 2026-12-21:** from a fresh clone of this repository and `entity-core-rust`
side by side, `make build` and `make test` exit 0, **3366 passed / 0 failed / 45 ignored** across
70 test binaries; `make lint` exit 0. **The browser suite, the upgrade test and the two-browser
runs below have not yet been re-run for 0.12.0**; the table is 0.11.0's, measured 2026-12-04 on
the 0.11.0 candidate linked against the `entity-core-rust` 0.11.0 candidate.

| Gate | Result |
|---|---|
| `make check` | **exit 0.** Clippy, the linters below, and `make test`: **3329 passed / 0 failed / 41 ignored** across 51 test binaries. The ignored tests are fixture emitters the browser suite drives, plus tests that need a live publisher from another implementation |
| `make lint` | **exit 0.** Clippy, the UI-atom, network, cache-policy, encoding and vocabulary linters, and the i18n set: 30 locales × 1509 keys, structurally clean. 135 of those keys changed in English after their translations were written, so some locales still show the older wording |
| `make test-tauri` | **exit 0.** The desktop shell is compiled and linted (`make lint-tauri`); it has no tests of its own. The desktop's native peer and its services are tested inside `make test` |
| `make wasm-release` | exit 0, from a clean tree |
| `make e2e-worker` | **142 passed / 1 failed / 2 ignored**, 1244 s. **The invocation is part of the number:** `env -u WAYLAND_DISPLAY -u DISPLAY make e2e-worker WEBDRIVER=http://localhost:<port> E2E_HTTP_PORT=<port>`, headless, on a freshly created private Selenium node. **The failure is the known limit below:** in the experimental `?worker=1` mode a saved Knowledge Base article is lost on a reload. Every test of the default mode passed. The two ignored tests are the upgrade test (next row) and a measurement run by name |
| `make e2e-upgrade` | **PASS.** A profile written by 0.10.0 opens in this version, converted, with its data |
| `e2e-webrtc-comes-back` · `-chat` · `-pause` (twice) | **PASS** each: two browsers meeting through a rendezvous node. A chat comes back by itself after one side was away. Chat runs both ways over one channel. A page frozen for 150 s, as a phone in the background is, is back on *Connected* on both sides **1.1 s** after it wakes, run once with the frozen side having started the connection and once with the other side having started it; neither side showed *Connected* alone for longer than about a second |

**Say which suite you mean.** `make test` does not compile the browser suite at all (it is behind
the `e2e` feature), so a green `make test` says nothing about that file. `make lint` compiles it.

## What changed since the last snapshot

In 0.12.0: Peer Network draws every peer you have as a map you click, and Connections is only for
connecting. Notifications collect under a bell. A command palette and a User Guide reach every
command. Chat gained closed groups and a shared, signed lobby, and no longer polls. The desktop
gained a terminal, repositories and builds, and runs without a window as `entity-browser-node`.
Themes can style sites. Much of the sharing, files, feed and chat logic moved into the shared
Rust SDK, so the desktop and the page run the same code.

In 0.11.0: folders can be shared with a named
person and kept in sync across devices. Apps install as signed releases from a catalog, keep
their saves per publisher, and can hand things to each other; the Apps window can search a name
registry. Windows can be tiled and grouped onto desks, a reload brings the whole workspace back,
and links can open apps and documents. Reaching another peer directly is something you start and
that stops; a phone back from the background reconnects by itself, and a connection one side
stops using is closed on both sides. The desktop app enforces permissions by default. The
profile is stored in one IndexedDB database, which is a one-way conversion.

## Known limits

- **Whether a 0.11.0 peer can still chat and exchange files with 0.12.0 has not been tested.**
  Upgrade both sides.
- **Peer Network can say a Windows desktop offers a terminal.** It does not: on Windows the desktop
  runs programs but gives no terminal, and opening one is refused.
- **A computer you manage but cannot reach still shows its settings as if they could be changed.**
- **A peer on 0.10.0 cannot connect to this version at all**: the way two peers connect changed,
  so chat, file transfer and live updates need both sides on 0.11.0 or later. A site or feed a 0.10.0 peer
  published can still be opened and read.
- **Reaching a peer with no dialable address needs both sides trying within the same two
  minutes.** After a working link drops, the side that stayed keeps listening continuously for
  30 minutes, but only while the app is on screen: a browser pauses a tab in the background.
- **In the experimental `?worker=1` mode, a phone back from the background can keep showing
  *connected* to a peer that has stopped using the connection**, and neither side reconnects until
  the page is reloaded. The default mode closes such a connection on both sides.
- **A peer can read *connected* for a while after the other device has gone dark.** With a chat
  open it shows *reconnecting* after about 30 seconds; with nothing being sent, possibly not
  until something is. When the other device comes back the link is checked, and it reconnects
  within about a second if it has to.
- **Folder sync** has the limits listed under *Known limits — folder sync* in the 0.11.0 section
  of [`CHANGELOG.md`](../CHANGELOG.md).
- **In the experimental `?worker=1` mode, a saved Knowledge Base article can
  be lost on a reload.** The default storage mode is not affected.
- **A resolver that trusts the hosting server's index will serve a revoked registry binding if
  the host withholds the revocation.** This app's resolver walks the registry's signed root and
  is not affected. The registry emitter commits revocations to that root.
- **On the desktop, a device could be listed as connected after it had gone** if the desktop app was
  closed without a clean shutdown. The 0.11.0 kernel resets those records when a peer starts; that has
  not yet been checked against a long-lived desktop profile.

## Device verification — carried from 2026-09-20; item 5 re-checked 2026-12-04

None of these gates a release; each needs hardware or a person.

1. **Optimized bundle on Safari / iOS.** The `Dockerfile` pins binaryen 119, which fixes the
   funcref mis-optimization that threw on JavaScriptCore. Still to do: open the rebuilt bundle on a
   real iPhone and on desktop Safari.
2. **IndexedDB durability across restart on WebKitGTK: verified** by hand through
   `make tauri-run`. Safari/iOS on real hardware still wants the same check.
3. **Offering a file on Android.** Firefox for Android closes the file chooser itself; Chrome on
   the same phone works. No change in the app can fix it, and the app now says when it happens.
   Scoped to *picking a file to send*. `tools/picker-probe.html` is the nine-way probe.
4. **Full screen and wake lock in the Tauri WebView.** Both degrade honestly when absent. The
   outcomes to tell apart are *absent* and *works*.
5. **The on-screen keyboard on a phone, and a phone returning from the background.** Both are
   tested in a desktop browser that simulates them. A phone returning from the background was also
   checked on a real phone against a desktop browser on 2026-12-04: it reconnected within about a
   second, whichever side had started the connection.
6. **Two devices on two different networks.** Two devices on one network was run on real hardware.
   Crossing networks needs a second physical location.

## Why there are no commit pins

Published commits are authored fresh at each release, so a development-branch commit never
resolves for a reader outside this tree. This page cites the file, symbol or measurement a claim
rests on instead.
