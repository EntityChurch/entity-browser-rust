# entity-browser-rust — status

_Updated **2026-12-22**, for **0.12.0**. Upgrading from 0.11.0 is one way: a profile 0.12.0 opens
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

**For 0.12.0, measured 2026-12-22 on the code that is cut**, with `entity-core-rust` at the commit this repository pins, except where a row says otherwise: the upgrade test and the two-browser tests were run on earlier code that day, before a site's first load was made faster and apps were told light or dark. Neither change reaches what those tests exercise.
On 2026-12-21, a fresh clone of this repository and `entity-core-rust` side by
side passed `make build` and `make test`.

| Gate | Result |
|---|---|
| `make check` | **Its parts, each exit 0:** `make test` **3413 passed / 0 failed / 46 ignored**, `make lint` and `make lint-tauri`. The ignored tests are fixture emitters the browser suite drives, plus tests that need a live publisher from another implementation |
| `make lint` | **exit 0.** Clippy, the UI-atom, network, cache-policy, encoding, theme-token and vocabulary linters, and the i18n set over 30 locales |
| `make lint-tauri` | **exit 0.** The desktop shell is compiled and linted; it has no tests of its own. The desktop's native peer and its services are tested inside `make test` |
| `make wasm-release` | exit 0 |
| `make e2e-worker` | **158 passed / 2 failed / 2 ignored**, 1428 s, headless: `make e2e-worker WEBDRIVER=http://localhost:<port>`, on a fresh private Selenium node. **The long test that opens every window in `?worker=1` mode fails at the known limit below** (a Knowledge Base article lost on a reload). **A Shell window came back at its default folder after a reload** in `?worker=1` mode, the second time in a full run since 12-03; alone it passed 3 runs of 3, in both modes. It is not shown to predate this version. The two ignored tests are the upgrade test (next row) and a measurement run by name |
| `make e2e-upgrade` | **PASS, from 0.11.0.** A profile the 0.11.0 release wrote opens in this version with its data and the same peer. It checks one stored record; the one-way conversion of files and kept conversations is covered by `make test` |
| `e2e-webrtc-chat` · `-comes-back` · `-pause` | **PASS** each: two browsers meeting through a rendezvous node. Chat runs both ways over one channel. A chat comes back by itself after one side was away. A page frozen as a phone in the background is, is back on *Connected* on both sides **1.0 s** after it wakes, run once |

**Say which suite you mean.** `make test` does not compile the browser suite at all (it is behind
the `e2e` feature), so a green `make test` says nothing about that file. `make lint` compiles it.

## What changed since the last snapshot

In 0.12.0: Peer Network draws every peer you have as a map you click, and Connections is only for
connecting. Notifications collect under a bell. A command palette and a User Guide reach every
command. Chat gained closed groups and a shared, signed lobby, and no longer polls. The desktop
gained a terminal, repositories and builds, and runs without a window as `entity-browser-node`;
a domain can build its own code and publish the builds. A browser can name itself, and a peer you
connect to is shown by that name beside its key, where it can read it.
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
- **On Windows the desktop gives no terminal and runs no builds**, and asking it for a terminal is
  refused with that reason.
- **A computer you manage but cannot reach still shows its settings as if they could be changed.**
- **A peer on an older build shows by its key alone**, because it does not let other peers read its name. It
  shows its name once it runs this version.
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
- **Folder sync**, as of this version (each line checked against the code; two of 0.11.0's limits are
  gone, below):
  - **Folders sync only while a browser tab or the desktop window is open.** The desktop's background
    peer can keep a folder current, but nothing in this version asks it to.
  - **A file over 16 MiB never arrives**, so a folder holding one never reads as fully kept.
  - **Deleting a file does not free its space** on the devices that already held it.
  - **A device that keeps someone else's shared folder syncs it from that one device**, not from the
    other devices that keep it too.
  - **A sync that never finishes gives up after 10 minutes**, so the next one can run. The cause of the
    rare sync that never finishes has not been found.
  - **Folder sync has been checked against one other program:** Workbench Go, one folder kept in both
    directions between its shell and this app's desktop peer. No other program has been checked.
  - *Not checked for this version:* whether the experimental `?worker=1` mode still notices a change on
    a 30-second timer rather than at once.
  - **No longer limits:** many saves while two devices are apart no longer turn every changed file into
    a conflict (0.11.0 stopped looking for shared history after 1,000 versions; this version reads all
    of it), and an open conflict no longer holds up the rest of the folder — it travels to every device
    that keeps the folder, with both versions kept, until somebody resolves it.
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
