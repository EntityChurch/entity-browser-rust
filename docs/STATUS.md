# entity-browser-rust — status

_Updated **2026-11-24**. The manifests say **0.10.0**, the last release. The development branch
carries the unreleased work listed under `[Unreleased]` in [`CHANGELOG.md`](../CHANGELOG.md),
including changes that break compatibility with 0.10.0. Read that section before upgrading._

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
reach the others. Arrange
windows into desks. Publish a site, a set of apps, a feed and a name registry, each under one
signed root.

**What a deployer can do.** Declare a deployment's posture in `/entity-deployment.json`, and have
it apply to returning visitors as well as new ones. Publish byte-reproducible trees with a pinned
clock, and run a static name registry that issues and revokes bindings (`entity-browser registry`).

## Gate state

Measured **2026-11-24** on one build: this application's development tip, linked against a
named `entity-core-rust` commit (`CORE_RUST_REF=<ref>`). Both halves are stamped into the built
`index.html`, and `make build-pair` bracketed the browser runs.

| Gate | Result |
|---|---|
| `make test` | **3015 passed / 0 failed / 34 ignored.** The ignored tests are fixture emitters the browser suite drives, plus tests that need a live publisher from another implementation |
| `make test-tauri` | **67 / 0** across 6 binaries. The desktop backend is outside the workspace, so it is not in the number above |
| `make lint` | **exit 0.** Clippy, the UI-atom, network, cache-policy, encoding and vocabulary linters, and the i18n set: 30 locales × 1339 keys, structurally clean |
| `make wasm` | exit 0 |
| `make e2e-worker` | **123 passed / 0 failed / 2 ignored**, 1123 s. **The invocation is part of the number:** `env -u WAYLAND_DISPLAY -u DISPLAY make e2e-worker WEBDRIVER=http://localhost:<port> E2E_HTTP_PORT=<port>`, headless, on a freshly created private Selenium node. With a display attached, the desktop WebView phase fails on the development host. The two ignored tests are the upgrade test, which needs a 0.10.0 build on disk (`make e2e-upgrade`), and a measurement run by name |
| `e2e-webrtc-chat` · `-feed` · `-shared-folder` · `-doc-app` | **PASS** each: two browsers meeting through a rendezvous node. Chat runs both ways over one channel. A feed is read over the live channel with every post attributed. A folder shared after connecting is found, kept, and stays in sync. An app on one browser reloads with the words the other wrote. `-doc-app` passed 2 of 2 after one failure in the test's own wait, which is fixed |

**Say which suite you mean.** `make test` does not compile the browser suite at all (it is behind
the `e2e` feature), so a green `make test` says nothing about that file. `make lint` compiles it.

## What changed since the last snapshot, in one paragraph

The last version of this page described 0.9.0. Since then: profiles are stored in one IndexedDB
database per profile (one-way for 0.10.0, see the CHANGELOG), and stored items are read from disk
as they are opened rather than held in memory. Peers enforce permissions: a connected peer reaches
only what was shared with it. Folders can be shared and kept in sync. Apps install as signed
releases with a catalog. Desktop mode and links that open things arrived. Live updates between
peers are now authorized by the subscriber's own deliver token, so a share no longer gives the
other peer permission to call into this app.

## Known limits

- **A peer on 0.10.0 cannot connect to this version at all**: the way two peers connect changed,
  so chat, file transfer and live updates need both sides on 0.11.0. A site or feed a 0.10.0 peer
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
- **On the desktop, a device can still be listed as connected after it has gone,** if the desktop app
  was closed without a clean shutdown. The record of who is connected is not reset when the desktop starts
  again. Browser-to-browser connections are not affected.

## Device verification — carried from 2026-09-20, not re-checked since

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
5. **The on-screen keyboard on a phone, and a phone returning from the background.** The page
   shrinking to the area the keyboard leaves, and reconnecting after the phone was in the
   background, are tested in a desktop browser that simulates both. A real phone is the check.
6. **Two devices on two different networks.** Two devices on one network was run on real hardware.
   Crossing networks needs a second physical location.

## Why there are no commit pins

Published commits are authored fresh at each release, so a development-branch commit never
resolves for a reader outside this tree. This page cites the file, symbol or measurement a claim
rests on instead.
