//! Shared-registry read coverage — **the enforcement point for B-48's class**,
//! as a source census rather than a runtime count.
//!
//! # The class, and why the lamp is not the gate for it
//!
//! On the Worker arm a synchronous tree read answers from the **per-prefix
//! cache mirror**, and the mirror holds only prefixes some `watch_prefix` has
//! primed. A surface that reads a shared registry without subscribing it
//! therefore reads **silently empty** — and says *"no connected peers"*, *"no
//! grant recorded"*, *"no origins"* to somebody who has them.
//!
//! The class has bitten repeatedly: `list_child_pages`, the site-mode toggle,
//! the `settings/ui` entity (B-47), and the connections registry read by **two**
//! windows at once (Chat's start-a-chat picker and the Apps window's Saves
//! *send to* picker, both 2026-10-29). B-48 asked what the standing enforcement
//! point should be, and proposed a **baseline-ratcheted count of the
//! `audit-worker-reads` lamp's warnings** in the e2e Worker arm.
//!
//! ## ⛔ That proposal does not work, and the reason is measurable
//!
//! **The lamp's warning count is a function of which windows are open, not of
//! the code.** Every window in AP41's `Care::Hydrates` class performs an
//! uncovered synchronous read at construction — deliberately, compensated by
//! `hydrate_durable`'s authoritative `get_entity_async`. There were eight such
//! windows; B-50 made it eleven. So the number a session reports depends on the
//! window set it happened to open, and a single baseline cannot be both correct
//! for a run that opens Settings and correct for a run that does not. A ratchet
//! over that number is a flaky gate wearing a ratchet's clothes.
//!
//! **And the lamp structurally cannot see the half that matters.** It warns
//! about reads that actually *run*. The Apps window's two connections reads sit
//! behind the Saves **panel**, and the 2026-10-29 runtime sweep — driven across
//! all 28 spawnable window types — **did not find them**. They were found by a
//! source-level check. *A source check reaches code a browser did not walk,
//! which is exactly the half a runtime instrument cannot cover.*
//!
//! So the lamp stays what its own comment says it is: an **opt-in hunting
//! tool**, for the session where you are chasing a "renders empty on Worker,
//! fine on Direct" bug. This file is the standing gate.
//!
//! # What this checks, and the one real distinction in it
//!
//! Coverage is **not** a per-window property. It is a property of the live
//! subscription set, and a registry can be covered three ways — only two of
//! which are sound:
//!
//! * **by the reading surface itself** — sound, and it also means a registry
//!   change repaints that surface.
//! * **by a standing, app-lifetime subscriber** ([`Cover::Standing`]) — sound
//!   for *reading*. It primes the mirror for everybody. It does **not** mark any
//!   window dirty, so a surface relying on it renders correctly but will not
//!   re-render when the registry changes; where that bound exists it is stated
//!   at the reader (the Apps window's *"an origin registered after this window
//!   opens needs a re-open"*).
//! * **by another window that happens to be open** — ⛔ **the bug class.** It is
//!   indistinguishable from working, right up until the user opens a different
//!   set of windows. This is what "whether Chat worked depended on which other
//!   window you had open" means.
//!
//! So each registry declares which of the two sound forms it uses, and that is
//! the whole decision this table encodes.
//!
//! # Why this walks `src/shell/views/` instead of carrying a list
//!
//! ⚠⚠ **It replaces a hand-maintained one that had a hole, and the hole had
//! three defects in it.** `src/adapters/connectivity/connections.rs` carried
//! `every_window_that_reads_the_connections_registry_also_subscribes_it` over an
//! `include_str!` roster of six modules, plus a completeness check
//! (`the_connections_reader_roster_is_complete`) over a **second** hand list.
//! Both passed. But a completeness check keyed to a hand list only proves the
//! two lists agree with each other — a reader in neither is invisible to both.
//!
//! Measured 2026-10-29: **eight** view modules read that registry, not six.
//! `shell` and `access_log` were in neither list, and `shell`'s read was a real
//! uncovered defect (`PeersBinding::connected_peers`, which its own doc calls
//! the source of truth for connected remotes). Walking the directory found it
//! in one pass. `tests/window_hydration_census.rs` had already earned this
//! exact lesson — *"a literal grep for the type string missed three surfaces
//! the last time this was counted by hand"* — and the argument the old roster
//! gave for staying hand-made (*"walking would silently cover a new module with
//! no decision taken"*) is backwards: under a walk, a new reader that does not
//! subscribe **fails this gate** and the author is forced to decide. Under a
//! list, it ships.
//!
//! # What this is NOT
//!
//! A crude textual check, deliberately, and a **floor rather than a proof**: it
//! cannot tell whether the subscription is on the right peer, whether it runs on
//! every path, or whether a prefix really covers the paths read under it. A
//! floor that would have caught every shipped instance of this class is worth
//! more than a proof nobody writes. The per-peer question is live and real — a
//! `WindowScope::Peer` window bound to a non-system peer reads a *different*
//! prefix than a standing system-peer subscriber covers — and is named here
//! rather than silently assumed away.
//!
//! [B-47, B-48, B-50, AP41, D15, `src/adapters/entity/peers_worker.rs::warn_if_unsubscribed`,
//!  `tests/window_hydration_census.rs`, `tests/escape_hatch_budget.rs`]

use std::collections::BTreeMap;
use std::path::Path;

/// How a shared registry's Worker-arm mirror gets primed.
#[derive(Debug, Clone, Copy)]
enum Cover {
    /// Every `src/shell/views/` module that reads it must subscribe it itself.
    PerReader,
    /// A standing, app-lifetime subscriber primes it for everybody. Names the
    /// non-view file that holds the subscription, which is asserted — so this
    /// row cannot survive the subscription being deleted.
    Standing { file: &'static str },
}

struct Registry {
    /// What a person calls it.
    name: &'static str,
    /// Reader symbols. A view module naming **any** of these is a reader.
    readers: &'static [&'static str],
    /// The `app_paths` helper a covering subscription must name.
    subscription: &'static str,
    cover: Cover,
    /// What the user sees when an uncovered read answers empty. This is in the
    /// failure message, because *"add a watch_prefix"* without it reads as
    /// ceremony and gets satisfied rather than understood.
    symptom: &'static str,
    /// Reader modules that are **not windows** — the module that renders them
    /// is, and that is where the subscription lives. `(reader, host)`.
    ///
    /// Each row is checked both ways: the reader must still read, and the host
    /// must still subscribe. A row that stops being true fails rather than
    /// quietly excusing a module.
    hosted: &'static [(&'static str, &'static str)],
}

/// Every app-tier registry that more than one surface reads synchronously.
///
/// **Adding a row is a decision**: pick `PerReader` and make every reader
/// subscribe, or pick `Standing` and name the file that primes it for everyone.
/// Do not add a row to make a red test green.
const REGISTRIES: &[Registry] = &[
    Registry {
        name: "connections (remembered/connected peers)",
        readers: &["read_connections", "read_connected"],
        subscription: "connections_prefix",
        cover: Cover::PerReader,
        symptom: "the surface tells the user they have no connected peers while they have them \
                  — Chat's picker said \"Connect to a peer (Peer Connections) to start a chat\" to \
                  somebody who already had one, naming the very window whose presence \
                  accidentally fixed it",
        hosted: &[],
    },
    Registry {
        name: "authz (our own grant decisions)",
        readers: &["read_authz"],
        subscription: "authz_prefix",
        cover: Cover::PerReader,
        symptom: "a granted device reads as UNGRANTED — the Access Log's observed-vs-authorized \
                  pairing reported \"no grant recorded\" for every peer, which is the worst \
                  direction for a security-review surface to fail in",
        hosted: &[],
    },
    Registry {
        name: "peers registry (the hosted-peer roster)",
        readers: &["peer_registry::read_registry", "read_registry"],
        subscription: "peers_registry_prefix",
        cover: Cover::PerReader,
        symptom: "the native System backend cannot be resolved, so inbound rows bucket under the \
                  SYSTEM_BACKEND_KEY sentinel permanently — a fallback meant for the boot window \
                  where the backend registers asynchronously",
        // (`system_peers`, hosted by System Overview, was deleted 12-13 (k): its cards
        // repeated the Peers table. System Overview reads the registry itself and
        // holds the subscription.)
        hosted: &[],
    },
    Registry {
        name: "site origins (peer id -> http origin)",
        readers: &["origins::list_origins", "origins::get_origin"],
        subscription: "site_origins_prefix",
        // `SiteOverlay::new` subscribes it on the SYSTEM peer, for the whole
        // session, because the MultiResolver reads it per frame. Readers owe
        // nothing for the *read*; what they owe, and state, is the re-render
        // bound — see the module docs.
        cover: Cover::Standing { file: "src/shell/dom/site_overlay.rs" },
        symptom: "a registered foreign origin resolves to None, so published apps and cross-peer \
                  site links silently fall back to whatever is local",
        hosted: &[],
    },
    Registry {
        name: "connectors (signaling nodes)",
        readers: &["read_connectors", "selected_connector", "node_in_force"],
        // `ConnectorRegistry::new` is constructed unconditionally in
        // `EntityApp::new` and lives for the session; its own doc says why
        // (`read_connectors` would otherwise look empty to every reader).
        subscription: "connectors_prefix",
        cover: Cover::Standing { file: "src/adapters/connectivity/connectors.rs" },
        symptom: "the connector list reads empty, so the shell's `net` preflight and the pairing \
                  surface report no signaling node is configured",
        hosted: &[],
    },
];

fn crate_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every `src/shell/views/<surface>/` directory mapped to the concatenated text of
/// every `.rs` file beneath it. A surface is a directory; a nested helper
/// module belongs to the surface containing it.
fn surface_sources() -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let views = crate_root().join("src/shell/views");
    for entry in std::fs::read_dir(&views).expect("read_dir src/shell/views") {
        let path = entry.expect("dir entry").path();
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().expect("dir name").to_string_lossy().to_string();
        let mut body = String::new();
        let mut stack = vec![path];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("read_dir surface") {
                let p = e.expect("dir entry").path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
                    body.push_str(&std::fs::read_to_string(&p).expect("read source"));
                    body.push('\n');
                }
            }
        }
        out.insert(name, body);
    }
    out
}

/// Strip `//`-comment tails so prose naming a symbol does not read as a call.
///
/// Load-bearing in **both** directions here, and `window_hydration_census.rs`
/// earned the lesson the expensive way: without it, a module whose comment
/// explains that it deliberately does *not* read a registry is counted as a
/// reader, and the only way to silence it is to lie to the table. With it, a
/// module that really reads one is still counted — including when the prose
/// sits above the code.
fn code_only(body: &str) -> String {
    body.lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The view modules whose **code** — never their prose — call any of `readers`.
fn readers_of(sources: &BTreeMap<String, String>, readers: &[&str]) -> Vec<String> {
    sources
        .iter()
        .filter(|(_, body)| {
            let code = code_only(body);
            readers.iter().any(|r| code.contains(r))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

#[test]
fn every_view_that_reads_a_shared_registry_is_covered_on_the_worker_arm() {
    let sources = surface_sources();
    let mut failures: Vec<String> = Vec::new();

    for reg in REGISTRIES {
        let readers = readers_of(&sources, reg.readers);
        let Cover::PerReader = reg.cover else { continue };

        for module in &readers {
            let code = code_only(&sources[module]);
            if code.contains(reg.subscription) {
                continue;
            }
            // Not a window: the module that renders it holds the subscription.
            if let Some((_, host)) = reg.hosted.iter().find(|(r, _)| r == module) {
                let host_code = sources
                    .get(*host)
                    .map(|b| code_only(b))
                    .unwrap_or_else(|| panic!("`{host}` is not a directory under src/shell/views/"));
                if host_code.contains(reg.subscription) {
                    continue;
                }
                failures.push(format!(
                    "{module}: reads `{}` and is declared as hosted by `{host}`, but `{host}` \
                     does not name `{}` either",
                    reg.name, reg.subscription
                ));
                continue;
            }
            failures.push(format!(
                "{module}: reads `{}` but never names `{}`\n      symptom on the Worker arm: {}",
                reg.name, reg.subscription, reg.symptom
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "these view modules read a shared registry that nothing primes for them on the Worker \
         arm:\n\n  {}\n\n\
         A sync read answers from the per-prefix cache mirror, and the mirror holds only prefixes \
         some `watch_prefix` has primed — so the read is SILENTLY EMPTY. Fix it in the window's \
         `create`, on the peer the reader resolves against (these registries live on the SYSTEM \
         peer, whichever peer the window is bound to):\n\n  \
         let sys_pid = pm.system_peer_id().to_string();\n  \
         pm.watch_prefix(&mut window.watch, &sys_pid, app_paths::<prefix>(APP_ID, &sys_pid));\n\n\
         Do NOT satisfy this by relying on another window subscribing it. That is the bug class, \
         not the fix: it is indistinguishable from working until the user opens a different set \
         of windows.",
        failures.join("\n  ")
    );
}

/// A standing-coverage row is a claim about a specific file. Assert it, or the
/// row outlives the subscription it points at and excuses every reader of that
/// registry on the strength of a comment.
#[test]
fn every_standing_subscriber_still_subscribes() {
    for reg in REGISTRIES {
        let Cover::Standing { file } = reg.cover else { continue };
        let body = std::fs::read_to_string(crate_root().join(file))
            .unwrap_or_else(|e| panic!("`{}` names `{file}`, which cannot be read: {e}", reg.name));
        let code = code_only(&body);
        assert!(
            code.contains("watch_prefix"),
            "`{}` is declared `Standing {{ file: \"{file}\" }}` but that file installs no \
             `watch_prefix` at all",
            reg.name
        );
        assert!(
            code.contains(reg.subscription),
            "`{}` is declared `Standing {{ file: \"{file}\" }}` but that file does not name \
             `{}` — the standing subscription this row vouches for is gone, and every reader of \
             this registry is now uncovered while this gate reports clean",
            reg.name,
            reg.subscription
        );
    }
}

/// Where the path builders a registry row names are defined: the app's own and the convention's.
const PATH_HELPER_HOMES: [&str; 2] = ["src/base/app_paths.rs", "../entity-core-rust/bindings/sdk-conventions/convention/src/app_paths.rs"];

/// **The instrument's own self-check.** A registry whose reader symbols match
/// nothing has gone stale — renamed, moved, or deleted — and from the outside a
/// stale row is indistinguishable from a clean sweep. That is the exact failure
/// mode every other census in this repo guards against.
#[test]
fn no_registry_row_has_gone_stale() {
    let sources = surface_sources();
    for reg in REGISTRIES {
        let readers = readers_of(&sources, reg.readers);
        assert!(
            !readers.is_empty(),
            "no view module reads `{}` any more (looked for {:?}). Either the reader was renamed \
             — in which case update `readers` — or the registry is gone and the row should be \
             dropped. Left alone, this row reports a clean sweep of nothing.",
            reg.name,
            reg.readers
        );
        // Both homes of a path builder (`DESIGN-2026-12-09-f` §3): the app's own, and the
        // convention's. A home that is not there is a red, never a skip: a census that reads no
        // file reports every marker missing for the wrong reason.
        let homes = PATH_HELPER_HOMES.map(|h| {
            std::fs::read_to_string(crate_root().join(h))
                .unwrap_or_else(|e| panic!("{h}: {e} — a path-helper home moved; re-point PATH_HELPER_HOMES"))
        });
        assert!(
            homes.iter().any(|s| s.contains(&format!("pub fn {}", reg.subscription))),
            "`{}` names `{}` as its subscription marker, but no path-helper home ({PATH_HELPER_HOMES:?}) has \
             `pub fn {}` — a marker that matches no real path helper can never be found, so \
             this row would fail every reader for the wrong reason (or, if it is also absent \
             from the readers, pass vacuously)",
            reg.name,
            reg.subscription,
            reg.subscription
        );
    }
}

/// Every `hosted` row is an exemption, and an exemption that has stopped being
/// true is the most dangerous kind of row in a file like this.
#[test]
fn every_hosted_exemption_is_still_true() {
    let sources = surface_sources();
    for reg in REGISTRIES {
        for (reader, host) in reg.hosted {
            let body = sources
                .get(*reader)
                .unwrap_or_else(|| panic!("`{reader}` is not a directory under src/shell/views/"));
            let code = code_only(body);
            assert!(
                reg.readers.iter().any(|r| code.contains(r)),
                "`{reader}` is exempted as a hosted reader of `{}` but no longer reads it — drop \
                 the row rather than leaving a standing exemption behind",
                reg.name
            );
            assert!(
                sources.contains_key(*host),
                "`{reader}` is declared hosted by `{host}`, which is not a directory under \
                 src/shell/views/"
            );
        }
    }
}

/// `code_only`'s two-way falsifier, landed rather than performed once by hand.
/// Without the first half, a module's comment *explaining* that it does not
/// read a registry makes it a reader; without the second, the census stops
/// being one.
#[test]
fn prose_naming_a_reader_is_not_a_read_and_does_not_mask_one() {
    let prose_only = r#"
//! This window never calls `read_connections`; see Peer Connections for why.
/// Connected peers come from the binding, not from `read_connections`.
fn render() {}
"#;
    assert!(
        !code_only(prose_only).contains("read_connections"),
        "a doc comment explaining that a surface does NOT read a registry is not a read — if \
         this fails, the census demands a subscription from modules with nothing to subscribe, \
         and the only way to satisfy it is to put a false row in the table"
    );

    let real = "fn peers(&self) -> Vec<String> { crate::connections::read_connected(self.peers) }";
    assert!(
        code_only(real).contains("read_connected"),
        "and a module that really reads one is still counted — otherwise this is not a census"
    );

    let both = format!("{prose_only}\n{real}");
    assert!(
        code_only(&both).contains("read_connected"),
        "prose must not mask a real read below it"
    );
}

/// Print the whole census, so a reader of the test output can see what is
/// covered and how — not just that nothing failed. A gate whose clean run says
/// nothing is a gate nobody can tell from a switched-off one.
#[test]
fn report_the_census() {
    let sources = surface_sources();
    for reg in REGISTRIES {
        let readers = readers_of(&sources, reg.readers);
        let how = match reg.cover {
            Cover::PerReader => "each reader subscribes it".to_string(),
            Cover::Standing { file } => format!("standing, in {file}"),
        };
        println!("  {} — {} reader(s), {}", reg.name, readers.len(), how);
        for m in &readers {
            let own = code_only(&sources[m]).contains(reg.subscription);
            let note = if own {
                "subscribes it"
            } else if reg.hosted.iter().any(|(r, _)| r == m) {
                "hosted (see table)"
            } else {
                "relies on standing coverage"
            };
            println!("      {m}: {note}");
        }
    }
}
