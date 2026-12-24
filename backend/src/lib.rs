//! **The backend peer (B) and its host services — with no window, and no
//! knowledge of one.**
//!
//! # What this crate is
//!
//! B is the desktop's core-rust native peer: *"the interconnection point — disk
//! access, governs and manages the system"* (operator, 2026-11-26;
//! `memory/desktop-tauri`, top entry). Everything B needs in order to exist and
//! to serve lives here: its construction on the SDK, its WebSocket listener, the
//! HTTP app server that hands the app to another device, the §6.5 rendezvous
//! mount, the router door, both log rings, the manager grant it self-seeds, and
//! the `config.toml` it remembers itself from.
//!
//! # ⛔⛔ What this crate must never contain
//!
//! **Anything that knows which front end is attached.** No window, no tray, no
//! IPC, no `tauri::` — the manifest says so and the absence of the dependency
//! enforces it. The operator's framing, 2026-11-26: *"technically we don't even
//! need tauri and could just load the webserver and websocket to the core rust
//! peer which may be where we end up … we need to make it flexible and
//! potentially have different backend/frontend architectures."*
//!
//! So the direction of dependency is **shell → backend, never backend → shell**:
//! `src-tauri/` depends on this crate and adds a window; a windowless binary
//! would depend on it and add nothing. ⇒ **a front end is a consumer of B, and
//! B does not have one.**
//!
//! Three seams exist because of that rule, and each one is a place a shell
//! *supplies* something rather than this crate *reaching* for it:
//!
//! 1. **Assets** — [`app_server::start`] takes an `Arc<dyn Assets>`. The shell
//!    owns the app bundle; this crate serves whatever it is handed.
//! 2. **The logger** — this crate uses the `log` **facade** and installs no
//!    implementation. Which logger exists is the shell's choice.
//! 3. **Dying** — a fatal condition is *returned*, never acted on. ⛔ The
//!    app-server port refusal (`B-130`) is the one that matters: the shell must
//!    still **refuse to run**, and [`Backend::ensure_spa_server`]'s `Err(`[`Fatal`]`)`
//!    is how it is told (`#[must_use]`, so dropping it is a warning). A shell
//!    that logs it and carries on re-opens a measured bug.
//!
//! Why the split happened and what moved:
//! `docs/plans/DESIGN-2026-11-26-i-THE-BACKEND-IS-A-PROCESS-NOT-A-WINDOW-…`.

use std::path::PathBuf;

/// The two in-memory rings. Both are **rings with a cursor, deliberately** — a
/// log in a durable tree is unbounded growth in the person's `store.db` with no
/// retention story (`REVIEW-2026-11-26-h` §7).
pub mod access_log;
pub mod backend_log;

/// The HTTP server that hands the app to another device on the network.
pub mod app_server;
mod isolation_headers;

/// `~/.entity/peers/{name}/{keypair,config.toml,store.db}` — B's own memory of
/// itself, and the one store that must be readable **before B exists**
/// (`REVIEW-2026-11-26-h` §4 Option A's sharp line: *does B have to exist in
/// order to read this?* If yes, it stays here and never moves to the tree).
pub mod persistence;

/// The manager grant B self-seeds for the front end that designated it.
pub mod manager_grant;
// B's one road for changing who may do what on it: write, revoke what it withdrew, ring.
pub mod policy;

/// Asking the router to forward B's port (PCP / NAT-PMP, RFC 6887).
pub mod port_mapping;

/// Mounting `system/signaling` so B *is* the rendezvous rather than calling one.
pub mod signaling_node;
/// §9.3 reflection — RFC 5389 STUN Binding, the node's second listener (`B-411`).
pub mod stun_reflector;

/// ⭐ B runs the roster on its duty thread (`DESIGN-2026-11-27-j` S4.2; `DESIGN-2026-12-08-j`).
mod folder_loop;

/// ⭐ **B's lifecycle and the host services around it** — [`host::Backend`] is
/// the value a front end holds. Read its module doc before adding a verb.
pub mod host;
/// `app/host-settings`: B's settings as a record in its tree, changed by a caller with a grant (`B-376`).
pub mod host_settings;
/// `host/process` for the manager's terminal pane, served only when the person asks (`B-375`).
pub mod terminal;
/// `host/workload` for builds on this host, always served on the runners a probe shows work (`B-406`).
pub mod builds;
/// A domain's peer builds the code host's published version, headless, and exits (`B-407`).
pub mod domain_build;
/// Directories this host versions as repositories on B at start (`B-374`, `ENTITY_BROWSER_REPOS`).
mod repos_at_start;
/// A program this host starts gets the host's environment, not the AppImage's.
pub mod host_env;

pub use host::{Backend, Fatal};

/// Best-effort detection of this host's primary LAN IP — the address
/// another device on the same network (e.g. a phone being paired) uses
/// to reach this machine.
///
/// Uses the standard "connect a UDP socket toward a public address and
/// read back the local interface the OS picked" trick: UDP `connect`
/// only sets the socket's default route, so **nothing is transmitted**,
/// and it needs no external crate (supply-chain conscious). Loopback /
/// unspecified results are rejected so we never advertise an
/// unreachable address. Returns `None` when the host is offline.
pub fn local_lan_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // 8.8.8.8 is only a routing hint; no packet leaves the machine.
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip)
    }
}

/// Convert a listener-bound address (which may use the wildcard
/// `0.0.0.0` / `[::]` for "all interfaces") into one that's actually
/// connectable from a client — wildcards are valid to listen on but a
/// browser rejects them as a connect target.
///
/// We substitute the host's **LAN IP** so the reported address is
/// reachable both from the local WebView and from another device on the
/// network (phone pairing). Only when LAN detection fails (host offline)
/// do we fall back to loopback, which still works for the same-machine
/// WebView.
pub fn connectable_addr(listen_addr: &str) -> String {
    let sub = local_lan_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    listen_addr
        .replace("ws://0.0.0.0:", &format!("ws://{sub}:"))
        .replace("ws://[::]:", &format!("ws://{sub}:"))
        .replace("tcp://0.0.0.0:", &format!("tcp://{sub}:"))
        .replace("tcp://[::]:", &format!("tcp://{sub}:"))
}

/// Render a bound socket address as something a person can type on another
/// device. A wildcard bind (`0.0.0.0`) is not an address anyone can reach; the
/// listener-side twin of [`connectable_addr`], for a `SocketAddr` rather than a
/// URL string.
pub fn connectable_host(addr: std::net::SocketAddr) -> String {
    if addr.ip().is_unspecified() {
        let host = local_lan_ip().map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        format!("{host}:{}", addr.port())
    } else {
        addr.to_string()
    }
}

/// Tree prefix the backend peer exposes its shared filesystem root at.
/// A connected peer (e.g. a paired phone) lists/reads under
/// `entity://{backend}/host/filesystem/shared/…`. See
/// `docs/architecture/reviews/DESIGN-CROSS-DEVICE-FILE-TRANSFER.md` §7.
///
/// ⭐ **THIS ONE IS AUTHORITATIVE** — it is the path actually mounted. Two other
/// declarations have to follow it and no compiler can make them: the browser's
/// `src/domain/files/local_files.rs::SHARE_PREFIX`, and the
/// `host/filesystem/shared/*` resource scope in `manager_grant.rs`, which is the
/// capability that *authorizes* the read. `tools/share-prefix-check.py` in
/// `make lint` compares all three (`B-89`).
/// **If you move this, move those in the same commit.**
///
/// ⚠ **The reason the app crate cannot simply import this was never the
/// workspace `exclude`** — the comment here used to say so, and
/// `DESIGN-2026-11-26-i` corrects it: a path dep works fine. The app library
/// keeps its parts **private on purpose** (dead-code analysis in a lib roots at
/// what it exports), and this crate is native-only while that one is
/// wasm-primary. Three declarations with a lint over them is still the right
/// answer; the false reason for it is not.
pub const SHARE_PREFIX: &str = "host/filesystem/shared/";

/// Label of the canonical, auto-provisioned system backend peer (B). Exactly
/// one exists per install; it is created idempotently at boot, is un-deletable
/// (mirrors the frontend system peer — S can minimize away but B stays), and is
/// the deterministic File Transfer / pairing target. Additional backend peers
/// created via `create_backend_peer` are advanced and carry other labels.
/// See `docs/architecture/reviews/DESIGN-SYSTEM-BACKEND-PEER.md` §10.
pub const SYSTEM_BACKEND_LABEL: &str = "system-backend";

/// Ensure the demo share directory exists and always has at least one
/// file to pull, then return its filesystem path.
///
/// **Slice 0 (design §7):** a single hardcoded, writable root over
/// `~/.entity/tori-share`, seeded with `welcome.txt` so a freshly paired
/// phone always sees something to pull. Writable so the phone can also
/// push (upload). Folder-picking + per-peer grants are Phase 1 — this is
/// the narrowest "prove the pipe" surface.
pub fn ensure_share_root() -> Option<PathBuf> {
    let dir = dirs::home_dir()?.join(".entity").join("tori-share");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::warn!("share root: create {:?} failed: {}", dir, e);
        return None;
    }
    let welcome = dir.join("welcome.txt");
    if !welcome.exists() {
        let body = "Hello from Tori-native! This file crossed the network as \
                    entities — a host/filesystem entity + a content blob/chunks — \
                    with no USB and no cloud.\n";
        if let Err(e) = std::fs::write(&welcome, body) {
            log::warn!("share root: seed welcome.txt failed: {}", e);
        }
    }
    Some(dir)
}

/// The three port-mapping fields, derived from **one** state.
///
/// One function rather than three expressions at six construction sites: the
/// invariant that matters is that they cannot disagree — an address beside a
/// note, or a note beside a working door — and six hand-written copies is
/// exactly where that starts happening.
pub fn map_fields(s: &port_mapping::MapState) -> (Option<String>, bool, Option<String>) {
    use port_mapping::MapState as M;
    match s {
        M::Disabled => (None, false, None),
        // Probing is "asked, no answer yet", and it carries NO note: a reason
        // shown before there is one would read as a failure that has not
        // happened. The UI's own "checking…" belongs to the `true` here.
        M::Probing => (None, true, None),
        M::Open { external, protocol } => (
            Some(format!("ws://{external}")),
            true,
            Some(format!("forwarded by your router via {protocol}")),
        ),
        M::Closed(why) => (None, true, Some(why.clone())),
    }
}

/// Does this environment ask for the **open** (`debug_open_grants`) posture?
/// `B-107`: the answer is NO unless somebody said so, and there are two
/// spellings of saying so because there were two spellings before the flip.
///
/// - `ENTITY_BROWSER_OPEN_GRANTS=1` — the post-flip name. Says what it does.
/// - `ENTITY_BROWSER_ENFORCE=0` — the pre-flip name, read in the only direction
///   that still carries information. **It is not dropped**: it is named in
///   twenty documents and in other repos' runbooks, and a knob that silently
///   stops meaning anything is worse than one that was removed loudly. After
///   the flip `ENFORCE=1` is simply the default restated, so it is accepted and
///   does nothing — which is the truthful behaviour, not a special case.
///
/// Anything else — unset, empty, `0`, a typo — enforces. ⭐ **A typo must land
/// on the SAFE side**, which is the whole reason this is a function with tests
/// rather than two inline `unwrap_or`s: the pre-flip code read
/// `unwrap_or(false)` on a var whose *absence* meant open, so a misspelled
/// opt-in was indistinguishable from not asking, and silently stayed wide.
pub fn open_grants_requested(open_var: Option<&str>, enforce_var: Option<&str>) -> bool {
    let truthy = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
    let falsey = |v: &str| v == "0" || v.eq_ignore_ascii_case("false");
    if open_var.is_some_and(truthy) {
        return true;
    }
    // Only the explicit falsehood is honoured here. An unset `ENFORCE` is not a
    // request for anything, and `ENFORCE=1` is the default said out loud.
    enforce_var.is_some_and(falsey)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐⭐ **`B-107`: the default is ENFORCE, and nothing ambiguous reaches the
    /// open posture.**
    ///
    /// The row this closes is *"every shipped desktop build grants every
    /// connecting peer everything"*, so the assertion that matters most is the
    /// first one — an environment that says nothing gets capabilities enforced.
    /// The rest exist because the pre-flip code read a single `unwrap_or(false)`
    /// where **absence meant open**: under that shape a misspelled variable, an
    /// empty value and a deliberate `0` all landed on wide-open and all looked
    /// identical in the log. Each of those is now an arm.
    #[test]
    fn an_unspoken_environment_enforces_and_only_an_explicit_word_opens() {
        // The one that ships.
        assert!(!open_grants_requested(None, None), "a default desktop build MUST enforce");

        // The post-flip opt-in, and its only truthy spellings.
        assert!(open_grants_requested(Some("1"), None));
        assert!(open_grants_requested(Some("true"), None));
        assert!(open_grants_requested(Some("TRUE"), None));

        // The pre-flip spelling, read in the only direction that still says
        // something. `ENFORCE=1` is now the default restated — accepted, inert.
        assert!(open_grants_requested(None, Some("0")), "ENTITY_BROWSER_ENFORCE=0 still opens");
        assert!(open_grants_requested(None, Some("false")));
        assert!(
            !open_grants_requested(None, Some("1")),
            "ENTITY_BROWSER_ENFORCE=1 is the default said out loud, not a request to open"
        );

        // ⛔ Everything ambiguous enforces. A typo in the opt-in must not read
        // as the opt-in, and must not read as absence-means-open either.
        for junk in ["", "0", "yes", "on", "enabled", "TRU", " 1"] {
            assert!(
                !open_grants_requested(Some(junk), None),
                "ENTITY_BROWSER_OPEN_GRANTS={junk:?} is not an opt-in and must enforce"
            );
        }
        // On the legacy variable the same holds, minus the two spellings that
        // genuinely mean "not enforcing" (covered above).
        for junk in ["", "yes", "on", "enabled", "FALS", " 0"] {
            assert!(
                !open_grants_requested(None, Some(junk)),
                "ENTITY_BROWSER_ENFORCE={junk:?} is not an explicit falsehood and must enforce"
            );
        }
    }

    /// **The reporting invariant: an address and a reason are never both
    /// present as a failure, and `None` is never one thing.**
    ///
    /// `external_addr: None` covers four different situations — nobody asked,
    /// still probing, refused, behind CGNAT — and the UI decides what to say
    /// from the *pair* of `port_mapping` and `port_mapping_note`. Deriving all
    /// three from one `MapState` in one function is what stops a surface
    /// showing an address beside "your router refused".
    #[test]
    fn the_three_reported_fields_cannot_disagree() {
        use port_mapping::MapState as M;

        // Nobody asked: not a failure, and must not read like one.
        assert_eq!(map_fields(&M::Disabled), (None, false, None));

        // Asked, no answer yet: "we are trying" WITHOUT a reason — a reason
        // here would report a failure that has not happened.
        let (addr, on, note) = map_fields(&M::Probing);
        assert_eq!((addr, on), (None, true));
        assert!(note.is_none(), "probing must not carry a failure reason");

        // Open: an address, and no failure note.
        let (addr, on, note) = map_fields(&M::Open {
            external: std::net::SocketAddrV4::new(std::net::Ipv4Addr::new(81, 2, 69, 142), 50000),
            protocol: "PCP",
        });
        assert_eq!(addr.as_deref(), Some("ws://81.2.69.142:50000"));
        assert!(on);
        assert!(note.is_some_and(|n| n.contains("PCP")), "say how it was opened");

        // Closed: the reason, and NO address — including after a mapping that
        // used to work, which is the staleness rule this whole path exists for.
        let (addr, on, note) = map_fields(&M::Closed("the router refused".into()));
        assert_eq!(addr, None, "a closed door has no address, even a remembered one");
        assert!(on, "we are still asking — that is different from not asking");
        assert_eq!(note.as_deref(), Some("the router refused"));
    }

    /// The env override is three-way, exactly like the rendezvous toggle's.
    /// Two capability toggles that resolve differently is how one of them ends
    /// up meaning something nobody expects.
    #[test]
    fn the_port_mapping_override_matches_the_rendezvous_one() {
        std::env::remove_var(port_mapping::ENV_ENABLE);
        assert!(port_mapping::resolve_enabled(true));
        assert!(!port_mapping::resolve_enabled(false));

        std::env::set_var(port_mapping::ENV_ENABLE, "1");
        assert!(port_mapping::resolve_enabled(false), "env forces on");
        std::env::set_var(port_mapping::ENV_ENABLE, "0");
        assert!(!port_mapping::resolve_enabled(true), "env forces off");

        // A typo is not a vote — it must not silently mean "off", which would
        // turn a misspelled override into a door nobody opened and nobody
        // noticed was shut.
        std::env::set_var(port_mapping::ENV_ENABLE, "please");
        assert!(port_mapping::resolve_enabled(true), "unrecognised defers to persisted");
        std::env::remove_var(port_mapping::ENV_ENABLE);
    }
}
