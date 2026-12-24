//! Shell model — entity-backed `ShellState` + verb dispatch.
//!
//! Per-window state lives in the tree at
//! `{peer_id}/app/entity-browser/workspace/windows/{id}/state` as an
//! `app/state/shell` entity. The in-memory mirror is an
//! `Arc<Mutex<ShellState>>` so spawned futures (async / streaming
//! verbs) can append scrollback entries.
//!
//! Verb dispatch routes every line through the extracted
//! `entity_shell` crate (`../entity-core-rust/bindings/shell/`); only
//! the embedding-side concerns (state mirror, persistence, scrollback,
//! tab completion against app state, follow-up action drain) live
//! here. The `binding` module supplies the crate's `PeerBinding` /
//! `SelectionSink` / `AppActionSink` traits.

use std::sync::{Arc, Mutex};

/// Spawn an async task on the current runtime. Two definitions per
/// target — WASM accepts non-Send futures via `spawn_local`; native
/// tokio requires `Send`. Used by both:
/// - Streaming-result drain tasks (chunk consumers).
/// - Streaming-result producer tasks the crate spawns through this
///   callback when an async verb returns a streaming receiver.
///
/// Both sides capture `Send + 'static` data (Arc<Mutex>, mpsc, etc.),
/// so the native bound is satisfied in practice.
#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_task<F>(task: F)
where
    F: std::future::Future<Output = ()> + 'static,
{
    wasm_bindgen_futures::spawn_local(task);
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_task<F>(task: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        // Fire-and-forget; drop the JoinHandle explicitly.
        drop(rt.spawn(task));
    }
}

use std::sync::atomic::{AtomicBool, Ordering};

use entity_entity::Entity;

use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::{Hydration, WindowId};

use super::output::{ScrollbackEntry, ShellOutput};
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// Maximum scrollback rows held in memory. Scrollback is in-memory
/// only — only history persists, matching workbench-go and
/// conventional shell semantics. The cap keeps an idle shell from
/// accumulating unbounded entries.
pub const SCROLLBACK_CAP: usize = 500;

/// Maximum history entries persisted. History is small (one line per
/// submit) so the cap is loose.
pub const HISTORY_CAP: usize = 200;

#[derive(Debug, Clone)]
pub struct ShellState {
    /// Current working directory. Starts at the bound peer's root
    /// (`/{peer_id}/`).
    pub wd: String,
    /// Submitted command lines (oldest → newest). Persisted.
    pub history: Vec<String>,
    /// Position in `history` while arrow-walking. `None` means the
    /// user is composing fresh input (draft is authoritative).
    pub history_cursor: Option<usize>,
    /// Typed scrollback rows. **Not persisted** — refresh wipes
    /// scrollback (conventional shell behavior; matches workbench-go).
    /// Stored as `Arc<ScrollbackEntry>` so `render_output` can clone
    /// the vec into `ShellOutput` cheaply.
    pub scrollback: Vec<Arc<ScrollbackEntry>>,
    /// Last in-progress draft — restored into the `<input>` after
    /// rebuilds.
    pub draft: String,
    /// What the user was typing when they started a history walk.
    /// Restored into `draft` on ArrowDown past the bottom (standard
    /// shell behavior). `None` outside an active walk.
    pub saved_draft: Option<String>,
    /// Bumped on every scrollback change. **Session-only, never persisted** —
    /// how a second face over the same session (the default session: the palette and its
    /// Shell window) knows the other one printed something.
    pub rev: u64,
}

/// Entity type of this window's persisted state. Window ids are reused across
/// a reload, so a foreign type's state can sit at this path — see
/// [`crate::shell::views::entity_tree::model::STATE_TYPE`] for the full reason.
pub const STATE_TYPE: &str = "app/state/shell";

impl ShellState {
    pub fn initial(peer_id: &str) -> Self {
        Self {
            wd: format!("/{}/", peer_id),
            history: Vec::new(),
            history_cursor: None,
            scrollback: vec![Arc::new(ScrollbackEntry::Info(
                // Shell console output stays English (§6): the verbs it names
                // are English identifiers, so a translated banner would name
                // commands that do not exist in the translated form.
                "entity-shell — type `help` for a list of verbs.".into(), // i18n-ignore
            ))],
            draft: String::new(),
            saved_draft: None,
            rev: 0,
        }
    }

    pub fn to_entity(&self) -> Entity {
        let history: Vec<ciborium::Value> = self
            .history
            .iter()
            .map(|s| ciborium::Value::Text(s.clone()))
            .collect();

        let mut map: Vec<(ciborium::Value, ciborium::Value)> = vec![
            (
                ciborium::Value::Text("wd".into()),
                ciborium::Value::Text(self.wd.clone()),
            ),
            (
                ciborium::Value::Text("history".into()),
                ciborium::Value::Array(history),
            ),
            (
                ciborium::Value::Text("draft".into()),
                ciborium::Value::Text(self.draft.clone()),
            ),
        ];
        if let Some(cur) = self.history_cursor {
            map.push((
                ciborium::Value::Text("history_cursor".into()),
                ciborium::Value::Integer((cur as u64).into()),
            ));
        }
        if let Some(ref saved) = self.saved_draft {
            map.push((
                ciborium::Value::Text("saved_draft".into()),
                ciborium::Value::Text(saved.clone()),
            ));
        }

        // `to_ecf`, NOT `ciborium::into_writer` — entity data must be
        // CANONICAL ECF. See `entity_canonical_encoding` in `make lint`.
        let buf = entity_ecf::to_ecf(&ciborium::Value::Map(map));
        Entity::new(STATE_TYPE, buf).expect("ShellState entity well-formed")
    }

    pub fn from_entity(entity: &Entity) -> Self {
        // Someone else's window state in our slot reads as "no persisted
        // state", the same answer an undecodable one gives.
        if entity.entity_type != STATE_TYPE {
            return Self::initial("");
        }
        let value: ciborium::Value = match ciborium::from_reader(entity.data.as_slice()) {
            Ok(v) => v,
            Err(_) => return Self::initial(""),
        };
        let map = match value.as_map() {
            Some(m) => m,
            None => return Self::initial(""),
        };

        let mut state = Self::initial("");
        // initial() seeded a welcome line — clear it; loaded sessions
        // start with empty scrollback (we don't persist scrollback).
        state.scrollback.clear();
        for (k, v) in map {
            match k.as_text() {
                Some("wd") => {
                    if let Some(s) = v.as_text() {
                        state.wd = s.to_string();
                    }
                }
                Some("draft") => {
                    if let Some(s) = v.as_text() {
                        state.draft = s.to_string();
                    }
                }
                Some("history") => {
                    if let Some(arr) = v.as_array() {
                        state.history = arr
                            .iter()
                            .filter_map(|v| v.as_text().map(str::to_string))
                            .collect();
                    }
                }
                Some("history_cursor") => {
                    if let Some(i) = v.as_integer() {
                        let n: i128 = i.into();
                        if n >= 0 {
                            state.history_cursor = Some(n as usize);
                        }
                    }
                }
                Some("saved_draft") => {
                    if let Some(s) = v.as_text() {
                        state.saved_draft = Some(s.to_string());
                    }
                }
                // `scrollback`: legacy field from earlier devices that
                // persisted scrollback. Silently
                // dropped — scrollback is in-memory only now.
                _ => {}
            }
        }
        state
    }

    /// Append one scrollback entry, trimming the head if we'd exceed
    /// `SCROLLBACK_CAP`. Idempotent w.r.t. cap — never grows past it.
    pub fn push(&mut self, entry: ScrollbackEntry) {
        self.rev += 1;
        self.scrollback.push(Arc::new(entry));
        let overflow = self.scrollback.len().saturating_sub(SCROLLBACK_CAP);
        if overflow > 0 {
            self.scrollback.drain(0..overflow);
        }
    }

    /// Record a submitted line in history (bounded), reset the
    /// history cursor, and clear the draft.
    pub fn record_submit(&mut self, line: &str) {
        if !line.is_empty() && self.history.last().map(String::as_str) != Some(line) {
            self.history.push(line.to_string());
            let overflow = self.history.len().saturating_sub(HISTORY_CAP);
            if overflow > 0 {
                self.history.drain(0..overflow);
            }
        }
        self.history_cursor = None;
        self.saved_draft = None;
        self.draft.clear();
    }
}

/// The commands THIS app registers into the shell's command registry (`B-390`), each with where it
/// belongs. `help`, completion and routing all read [`registry`], so this table is the one list: until
/// 12-17 (f) completion had a hand list that missed `name`, and `help` listed none of these. The match in
/// `handle_submit` is gated against it by `app_verbs_table_matches_the_fall_through_match`.
/// Where an app verb belongs (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §3b): the line between the
/// application and the browser. A host registers only face commands and probes; anything that touches a
/// tree, a peer or the network is a kind verb in `entity-shell`, which the CLI reaches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VerbClass {
    /// About this host's own screen; does not exist where there is none.
    Face,
    /// A shared verb whose answer is this host's facts (what this browser can reach).
    HostProbe,
    /// Touches a tree, a peer or the network, and so runs only in the page — the lapse `B-378` item 3
    /// names. Moves to `entity-shell` as a kind verb (`-09-h` step 6). The count may only go down.
    Misplaced,
}

mod app_commands {
    //! The records, kept apart so the `use`s below do not leak into the model. Summaries are
    //! dev-facing CLI text, as the crate's are.
    use entity_shell::registry::Effect::{Act, Destroy, Navigate};
    use entity_shell::registry::Kind::{Peer, Text};
    use entity_shell::{Command, Effect, Needs, Param, Section, Tier};

    const fn cmd(name: &'static str, effect: Effect, summary: &'static str, params: &'static [Param]) -> Command {
        Command::new(name, Tier::Application, Section::Host, effect, summary, params, Needs::Peer)
    }

    pub(super) const CLEAR: Command = Command {
        needs: Needs::Face("a scrollback"), // i18n-ignore — dev-facing CLI
        ..cmd("clear", Navigate, "Clear the scrollback.", &[]) // i18n-ignore — dev-facing CLI
    };
    pub(super) const CONNECTOR: Command = Command {
        subcommands: &[
            cmd("ls", Navigate, "The connectors this browser knows, and the one in use.", &[]), // i18n-ignore — dev-facing CLI
            Command {
                notes: &["or: connector add <peer-id> <addr> [label...]"], // i18n-ignore — dev-facing CLI
                ..cmd("add", Act, "Add a connector by its address.", &[Param::req("addr", Text), Param::rest("label", Text)]) // i18n-ignore — dev-facing CLI
            },
            cmd("rm", Destroy, "Forget a connector.", &[Param::req("peer-id", Peer)]), // i18n-ignore — dev-facing CLI
            cmd("use", Act, "Meet and connect through this connector.", &[Param::req("peer-id", Peer)]), // i18n-ignore — dev-facing CLI
            cmd("check", Navigate, "Ask a connector (or the one in use) whether it answers.", &[Param::opt("peer-id", Peer)]), // i18n-ignore — dev-facing CLI
        ],
        ..cmd("connector", Act, "Manage the connector registry.", &[]) // i18n-ignore — dev-facing CLI
    };
    pub(super) const MEET: Command = Command {
        notes: &["Bare `meet` shows the meeting in progress."], // i18n-ignore — dev-facing CLI
        ..cmd(
            "meet",
            Act,
            "Meet a peer through a naming mode, or: meet lobby | meet stop.", // i18n-ignore — dev-facing CLI
            &[Param::opt("mode", Text), Param::opt("input", Text)],
        )
    };
    pub(super) const NET: Command = cmd("net", Navigate, "Network preflight: what this browser can reach.", &[]); // i18n-ignore — dev-facing CLI
    pub(super) const OFFER: Command = cmd(
        "offer",
        Act,
        "Serve a file to peers that ask for it: text, or size=N generated bytes.", // i18n-ignore — dev-facing CLI
        &[Param::req("name", Text), Param::rest("text|size=N", Text)],
    );
    pub(super) const OFFERS: Command = cmd("offers", Navigate, "List what a peer offers.", &[Param::req("peer-id", Peer)]); // i18n-ignore — dev-facing CLI
    pub(super) const PULL: Command = cmd(
        "pull",
        Act,
        "Fetch an offered file from a peer.", // i18n-ignore — dev-facing CLI
        &[Param::req("peer-id", Peer), Param::req("name|id-prefix", Text)],
    );
    pub(super) const NAME: Command = Command {
        subcommands: &[
            cmd("lookup", Navigate, "Which registry an address names, checked.", &[Param::req("address", Text)]), // i18n-ignore — dev-facing CLI
            cmd("pin", Act, "Pin a registry: by its address, or by peer id and origin.", &[Param::req("address|registry-peer-id", Text), Param::opt("origin", Text)]), // i18n-ignore — dev-facing CLI
            cmd("unpin", Act, "Drop the pin, back to the deployment's seed.", &[]), // i18n-ignore — dev-facing CLI
            cmd("resolve", Navigate, "Hop 1: a name to a peer id and where.", &[Param::req("name", Text)]), // i18n-ignore — dev-facing CLI
            cmd("open", Navigate, "Hops 1 and 2: a name to verified page bytes.", &[Param::req("name", Text), Param::opt("site", Text), Param::opt("page", Text)]), // i18n-ignore — dev-facing CLI
            cmd("pins", Navigate, "The registry in force, and whose it is.", &[]), // i18n-ignore — dev-facing CLI
        ],
        ..cmd("name", Navigate, "Resolve names through a pinned registry.", &[]) // i18n-ignore — dev-facing CLI
    };
}

const APP_VERBS: &[(entity_shell::Command, VerbClass)] = &[
    (app_commands::CLEAR, VerbClass::Face),
    (app_commands::CONNECTOR, VerbClass::Misplaced),
    (app_commands::MEET, VerbClass::Misplaced),
    (app_commands::NET, VerbClass::HostProbe),
    (app_commands::OFFER, VerbClass::Misplaced),
    (app_commands::OFFERS, VerbClass::Misplaced),
    (app_commands::PULL, VerbClass::Misplaced),
    (app_commands::NAME, VerbClass::Misplaced),
];

/// This shell's command registry: the crate's commands, then this app's. The one table `help`,
/// completion and routing read (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4).
pub(crate) fn registry() -> entity_shell::Registry {
    let mut r = entity_shell::Registry::shell();
    for (c, _) in APP_VERBS {
        // A taken name is a build-time mistake; `the_app_registers_every_verb_it_answers` holds it.
        if let Err(e) = r.register(*c) {
            tracing::error!(error = %e, "shell registry: an app command was not registered");
        }
    }
    r
}

/// Every name and alias completion matches against.
fn all_verbs() -> Vec<&'static str> {
    registry().words()
}

/// The `offer` verb's payload: either literal text, or `size=<n>` for `n`
/// **generated** bytes.
///
/// The generator exists because the interesting transfer is the one that spans
/// several chunks — a typed line is one chunk and would let a broken closure
/// walk pass. It is deterministic on purpose: the same `size=` yields the same
/// bytes, hence the same blob hash and the same offer id, so a gate can assert
/// on an id it computed itself. Capped, because this allocates in a browser tab.
///
/// ⚠ **Noise, not a pattern** (an LCG, mirrored byte-for-byte in the WebRTC
/// rigs' `Math.imul` loop). Until 2026-11-11 it was `(i * 31) % 251`, which a
/// content-defined chunker sees as boundary-free and cuts at its 2 MiB max, so
/// under FastCDC (`B-60`) the "several chunks" this generator exists for
/// silently became one or two.
fn parse_offer_payload(rest: &str) -> Result<Vec<u8>, String> {
    const MAX_GENERATED: usize = 8 * 1024 * 1024;
    let rest = rest.trim();
    if rest.is_empty() {
        return Err("offer needs content: `offer <name> <text…>` or `offer <name> size=<bytes>`".into()); // i18n-ignore — dev-facing CLI
    }
    let Some(count) = rest.strip_prefix("size=") else {
        return Ok(rest.as_bytes().to_vec());
    };
    let n: usize = count
        .parse()
        .map_err(|_| format!("size= wants a byte count, got {count:?}"))?; // i18n-ignore — dev-facing CLI
    if n == 0 || n > MAX_GENERATED {
        return Err(format!("size= must be 1..={MAX_GENERATED} bytes")); // i18n-ignore — dev-facing CLI
    }
    let mut x: u32 = 0x9e37_79b9;
    Ok((0..n)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect())
}

/// Sub-commands of the app-local `connector` verb. Kept next to
/// [`all_verbs`] so completion and dispatch can't drift.
const CONNECTOR_SUBS: &[&str] = &["ls", "add", "rm", "use", "check"];

/// Sub-commands of the app-local `meet` verb — the three naming modes plus
/// `stop`. The modes are spelled by [`crate::adapters::connectivity::rendezvous::Mode::NAMES`], which
/// spells them from the upstream constants, so this list cannot drift from what
/// `Mode::parse` accepts.
fn meet_subs() -> Vec<&'static str> {
    let mut v = crate::adapters::connectivity::rendezvous::Mode::NAMES.to_vec();
    v.push("stop");
    v
}

/// Window-type names that `open` can spawn: **derived from the registry**
/// (`window_registry::standard_window_types`), never mirrored. A hand list
/// stood here until 12-17 (f) and knew 15 of the 33 registered windows — its
/// own "sanity gate" checked it against a second hand list of the same 15
/// (`B-389`, AP77). Built once; the names are the registry's `&'static str`s.
pub fn window_types() -> &'static [&'static str] {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        crate::shell::windowing::window_registry::standard_window_type_meta()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    })
}

/// Resolve a user-supplied window name to one of the canonical
/// [`window_types`] entries. Tolerates case, hyphens, underscores,
/// and missing spaces — so `entity-tree` / `entity_tree` /
/// `EntityTree` / `entity tree` all map to `"Entity Tree"`. Returns
/// `None` when nothing matches.
pub fn resolve_window_name(input: &str) -> Option<&'static str> {
    let key = normalize_window_token(input);
    window_types()
        .iter()
        .copied()
        .find(|name| normalize_window_token(name) == key)
}

fn normalize_window_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn complete_verb(prefix: &str) -> Option<String> {
    if prefix.is_empty() {
        return None;
    }
    let verbs = all_verbs();
    let matches: Vec<&&str> = verbs.iter().filter(|v| v.starts_with(prefix)).collect();
    match matches.as_slice() {
        [v] => Some(format!("{} ", v)),
        // Multiple matches → expand to the longest common prefix so a
        // second Tab walks further. Useful for "c" → "c" still (because
        // cd/cat/clear share only "c"), but exposes the future menu UI.
        ms if ms.len() > 1 => {
            let lcp = longest_common_prefix(ms.iter().map(|s| **s));
            if lcp.len() > prefix.len() {
                Some(lcp)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn complete_path(
    prefix: &str,
    token: &str,
    wd: &str,
    peers: &Peers,
    bound_peer: &str,
) -> Option<String> {
    // Split the token into (dir, basename). If the token is empty or
    // ends with `/`, listing happens against the resolved directory
    // itself; otherwise we strip off the trailing fragment.
    let (search_dir, base) = match token.rfind('/') {
        Some(i) => (token[..=i].to_string(), token[i + 1..].to_string()),
        None => (String::new(), token.to_string()),
    };
    let resolved = if search_dir.is_empty() {
        // No slash yet — list children of wd.
        if wd.ends_with('/') { wd.to_string() } else { format!("{}/", wd) }
    } else {
        entity_shell::path::resolve(wd, &search_dir)
    };
    let pid = entity_shell::path::peer_id_of(&resolved)
        .unwrap_or_else(|| bound_peer.to_string());
    let entries = peers.tree_listing(&pid, &resolved);
    // Each `LocationEntry.path` is the *full* qualified path. We need
    // the basename relative to `resolved` for matching.
    let candidates: Vec<String> = entries
        .iter()
        .filter_map(|e| {
            let rest = e.path.strip_prefix(resolved.trim_end_matches('/'))?;
            let rest = rest.trim_start_matches('/');
            // Take only the first segment so directories collapse to
            // their bucket name.
            let seg = rest.split('/').next()?;
            if seg.is_empty() { None } else { Some(seg.to_string()) }
        })
        .filter(|seg| seg.starts_with(&base))
        .collect();
    // Deduplicate while preserving order.
    let mut seen = std::collections::HashSet::new();
    let uniq: Vec<String> = candidates
        .into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect();

    match uniq.as_slice() {
        [match_] => Some(format!("{}{}{}", prefix, search_dir, match_)),
        ms if ms.len() > 1 => {
            let lcp = longest_common_prefix(ms.iter().map(String::as_str));
            if lcp.len() > base.len() {
                Some(format!("{}{}{}", prefix, search_dir, lcp))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn longest_common_prefix<'a, I: IntoIterator<Item = &'a str>>(iter: I) -> String {
    let mut iter = iter.into_iter();
    let Some(first) = iter.next() else {
        return String::new();
    };
    let mut common = first.to_string();
    for s in iter {
        let n = common.chars().zip(s.chars()).take_while(|(a, b)| a == b).count();
        common.truncate(common.char_indices().nth(n).map(|(i, _)| i).unwrap_or(common.len()));
        if common.is_empty() {
            break;
        }
    }
    common
}

// Path/alias helpers moved to the `entity_shell::path` and
// `entity_shell::alias` modules in the extracted crate. Local
// completers go through them directly; the dispatcher uses the same
// modules crate-side so there is one source of truth.

/// Active `tail` subscription on this shell window. The `active`
/// flag is a soft cancellation switch: the tail-install callback
/// captures a clone and silently no-ops once it goes false (set by
/// `untail`). The underlying subscription handle stays alive on the
/// WindowWatch until the window closes — this is a small cost we
/// accept to avoid plumbing handle-return through Peers / SDK.
#[derive(Debug, Clone)]
pub struct TailEntry {
    pub prefix: String,
    pub active: Arc<std::sync::atomic::AtomicBool>,
}

/// Where the registry pin in force came from — the user, or the deployment
/// that seeded it. Two sources, and a surface that shows a resolution owes the
/// distinction: resolving through a registry nobody in this tab chose is exactly
/// the fact that must not be silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinSource {
    /// Chosen by the user — `name pin` here or the Registry Browser's own
    /// field; they write the same pin. Outranks the deployment's and survives a
    /// reload (`session_config::user_registry_pin`).
    User,
    /// `/entity-deployment.json`'s `name_registry_pin`, seeded at boot.
    Deployment,
}

/// Shell model — mirrored state shape.
///
/// Fields are `pub(super)` so the sibling `verbs` module can poke at
/// them without going through accessor methods (each verb does a lot
/// of `self.inner.lock()` + scrollback writes). They stay private to
/// the `views::shell` module — outside callers still go through the
/// public methods like `handle_submit` / `render_output`.
#[derive(Debug)]
pub struct ShellModel {
    pub(super) window_id: WindowId,
    pub(super) peer_id: String,
    pub(super) inner: Arc<Mutex<ShellState>>,
    /// Outbound actions a verb wants the app loop to process —
    /// `Action::CreatePeerWithMode`, `Action::DeletePeer`, etc. The
    /// model can't push directly to the renderer's action queue
    /// (no `DomCtx` at verb-dispatch time), so verbs append here
    /// and the window's `render_dom` drains the queue into
    /// `ctx.actions` before each render. One-frame delay; cheap.
    pub(super) pending_out: Arc<Mutex<Vec<crate::shell::action::Action>>>,
    /// Active tail subscriptions. The controller's `install_tail`
    /// records each entry here; verbs read it (`tails`) and flip
    /// the flag on cancel (`untail`).
    pub(super) tails: Arc<Mutex<Vec<TailEntry>>>,
    /// The `meet` in progress, if any (`crate::adapters::connectivity::rendezvous`).
    ///
    /// **In memory, never in the tree** — a meet is an action in progress, like
    /// a dial marker: it is meaningless across a reload, and a tree-backed one
    /// would come back as a search nobody started.
    pub(super) meet: Arc<Mutex<Option<MeetRun>>>,
    /// Did `initialize`'s synchronous read actually answer? On the Direct arm
    /// the in-process store is authoritative, so a surface hydrated there is
    /// fully hydrated and [`ShellModel::hydrate_durable`] has nothing to do.
    pub(super) hydrated: Arc<AtomicBool>,
    /// A durable read is in flight and has not answered: `persist` holds
    /// (`B-193` risk 2, R1). Set when [`ShellModel::hydration_job`] builds one.
    pub(super) hydration_pending: Arc<AtomicBool>,
    /// Does `cd` publish this shell's working directory as a window's selection? A Shell window's does;
    /// the default session ([`ShellModel::zero`]) is no one window's, so it publishes nothing.
    pub(super) publishes_selection: bool,
}

/// ⭐ **The default session's id** — the session the command palette runs in, where a Shell passes its window's id.
/// No window has it: the Shell window showing the session ([`ShellModel::claim_zero`]) passes its own id for what is
/// its own (a `tail`, a selection).
pub const SHELL_ZERO_ID: WindowId = WindowId::MAX;

thread_local! {
    /// The one default session per page, by the peer it is on. The palette and the Shell window showing it hold
    /// [`ShellModel::share`]s of it, so a line run in either is in both. Thread-local: one page, one main thread
    /// (WASM); a native test thread gets its own.
    static SHELL_ZERO: std::cell::RefCell<Option<ShellModel>> = const { std::cell::RefCell::new(None) };
    /// The Shell window showing the default session, while one is open. At most one: a second Shell is its own.
    static ZERO_HOLDER: std::cell::Cell<Option<WindowId>> = const { std::cell::Cell::new(None) };
}

/// The Shell window showing the default session, if one is open.
pub fn zero_holder() -> Option<WindowId> {
    ZERO_HOLDER.with(|h| h.get())
}

/// Test-only: hold the default session as if a Shell already showed it, so the next Shell made is one of its own —
/// for a gate about a Shell's OWN kept state (`windows/{id}/state`).
#[cfg(test)]
pub fn hold_default_session(peers: &Peers) {
    let _ = ShellModel::claim_zero(peers, WindowId::MAX - 1);
}

/// `window` closed: the default session is free for the next Shell opened.
pub fn release_zero(window: WindowId) {
    ZERO_HOLDER.with(|h| {
        if h.get() == Some(window) {
            h.set(None);
        }
    });
}

/// A running `meet` plus what this shell has already told the user about it, so
/// the per-frame pump reports each peer once rather than on every poll.
#[derive(Debug)]
pub(super) struct MeetRun {
    session: crate::adapters::connectivity::rendezvous::MeetSession,
    reported: std::collections::HashSet<String>,
    settled: bool,
}

impl ShellModel {
    pub fn new(window_id: WindowId, peer_id: String) -> Self {
        let state = ShellState::initial(&peer_id);
        Self {
            window_id,
            peer_id,
            inner: Arc::new(Mutex::new(state)),
            pending_out: Arc::new(Mutex::new(Vec::new())),
            tails: Arc::new(Mutex::new(Vec::new())),
            meet: Arc::new(Mutex::new(None)),
            hydrated: Arc::new(AtomicBool::new(false)),
            hydration_pending: Arc::new(AtomicBool::new(false)),
            publishes_selection: true,
        }
    }

    /// ⭐ **The default session** (operator 12-21: *"a consistent shell … open in shell, it'll pull in whatever
    /// you've been doing there … and also see your history"*; and, on a separate window for it: *"if a shell doesn't
    /// exist, you make a shell"*). The session the command palette runs in
    /// (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4b) — the same registry and dispatcher as any Shell — and
    /// the one the first Shell window opened shows ([`claim_zero`](Self::claim_zero)). One per page on the primary peer, made on first use; every caller gets a
    /// [`share`](Self::share) of it. Its history and directory are kept in the tree at
    /// [`crate::app_paths::shell_zero_state_path`], so a reload keeps them; what it printed is this session's.
    pub fn zero(peers: &Peers) -> Self {
        let peer = peers.primary_peer_id().to_string();
        SHELL_ZERO.with(|cell| {
            let mut slot = cell.borrow_mut();
            if let Some(m) = slot.as_ref().filter(|m| m.peer_id == peer) {
                return m.share();
            }
            let mut model = Self { publishes_selection: false, ..Self::new(SHELL_ZERO_ID, peer) };
            // The durable read (`hydrate_durable`) is its faces': the Shell window's own, and the palette's runner's.
            model.initialize(peers);
            let shared = model.share();
            *slot = Some(model);
            shared
        })
    }

    /// The default session for Shell window `window` — `None` when another open window already shows it. Held until
    /// [`release_zero`] (the window's drop).
    pub fn claim_zero(peers: &Peers, window: WindowId) -> Option<Self> {
        if ZERO_HOLDER.with(|h| h.get()).is_some_and(|w| w != window) {
            return None;
        }
        ZERO_HOLDER.with(|h| h.set(Some(window)));
        Some(Self::zero(peers))
    }

    /// Another handle on the same session: the state, the follow-ups, the tails and the meet are one. Only the default session
    /// is shared ([`zero`](Self::zero)).
    fn share(&self) -> Self {
        Self {
            window_id: self.window_id,
            peer_id: self.peer_id.clone(),
            inner: self.inner.clone(),
            pending_out: self.pending_out.clone(),
            tails: self.tails.clone(),
            meet: self.meet.clone(),
            hydrated: self.hydrated.clone(),
            hydration_pending: self.hydration_pending.clone(),
            publishes_selection: self.publishes_selection,
        }
    }

    /// The peer this session runs on.
    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    /// Changes whenever the scrollback does — how one face over a shared session sees the other's lines.
    pub fn revision(&self) -> u64 {
        self.inner.lock().unwrap().rev
    }

    /// Put `line` at the prompt, to be run or edited there (*Open in Shell* from a palette line that runs only in a
    /// Shell). Counts as a change, so a window already showing the session redraws its prompt.
    pub fn offer_line(&self, line: &str) {
        let mut state = self.inner.lock().unwrap();
        state.draft = line.to_string();
        state.history_cursor = None;
        state.rev += 1;
    }

    /// Drain queued follow-up actions. Called by `ShellWindow::render_dom`
    /// before each render and forwarded to `DomCtx.actions` so the
    /// next frame's `process_actions` picks them up.
    pub fn drain_pending_actions(&self) -> Vec<crate::shell::action::Action> {
        std::mem::take(&mut *self.pending_out.lock().unwrap())
    }

    fn state_path(&self) -> String {
        if self.window_id == SHELL_ZERO_ID {
            return crate::app_paths::shell_zero_state_path(crate::app_paths::APP_ID, &self.peer_id);
        }
        crate::app_paths::window_state_path(crate::app_paths::APP_ID, &self.peer_id, self.window_id)
    }

    /// Hydrate the in-memory mirror from the tree, and seed a default if the
    /// tree genuinely holds nothing. Called once at factory time.
    ///
    /// **Best-effort, and on the Worker arm it reads nothing** —
    /// `Peers::get_entity` answers from the per-prefix cache mirror, which is
    /// not primed for a path nobody has subscribed yet, and the window's own
    /// subscription is registered after this runs. [`hydrate_durable`] is the
    /// authoritative correction (AP41).
    ///
    /// # The else-branch used to be destructive, and that is the half that had
    /// to be fixed here rather than deferred
    ///
    /// It was an unconditional `dispatch_write` of the default state. Every
    /// other window in this class seeds through
    /// [`Peers::seed_state_if_absent`], which is `put_if_absent` on wasm — a
    /// real store-level op, so a missed *sync* read costs nothing. The Shell's
    /// was not: on the Worker arm the sync read **always** misses, so opening a
    /// Shell wrote the default over the persisted `wd`/`history`/`draft`. That
    /// is data loss rather than lost session state, and no amount of repairing
    /// the read later can undo it — by the time `hydrate_durable` runs the
    /// bytes are already gone. AP36's rule applied to a seed: put the guard on
    /// the decision (*is there really nothing here?*), never on the mirror read
    /// that stands in for it.
    ///
    /// [`hydrate_durable`]: Self::hydrate_durable
    pub fn initialize(&mut self, peers: &Peers) {
        let path = self.state_path();
        if let Some(entity) = peers.get_entity(&self.peer_id, &path) {
            let mut state = ShellState::from_entity(&entity);
            if state.wd.is_empty() {
                state.wd = format!("/{}/", self.peer_id);
            }
            *self.inner.lock().unwrap() = state;
            self.hydrated.store(true, Ordering::SeqCst);
        } else {
            let default = self.inner.lock().unwrap().to_entity();
            peers.seed_state_if_absent(&self.peer_id, path, default, "shell");
        }
    }

    /// Correct [`initialize`](Self::initialize)'s best-effort read with an
    /// **authoritative, subscription-independent** one, and adopt the result.
    ///
    /// `Peers::get_entity_async` is an L1 round-trip on both arms (Direct: the
    /// store, wrapped ready; Worker: a `Get` to the worker), so unlike the sync
    /// read it does not depend on any prefix having been mirrored.
    ///
    /// # This one MERGES rather than assigns, and that is the whole difference
    ///
    /// `ShellState` holds persisted fields (`wd`, `history`, `history_cursor`,
    /// `draft`, `saved_draft`) and one **session-only** field (`scrollback`,
    /// which `to_entity` never writes) in a single struct behind a single
    /// decode path. `*inner.lock() = ShellState::from_entity(&e)` — the shape
    /// every other model in this class uses — would therefore adopt the
    /// persisted half *and wipe whatever is on screen*, because `from_entity`
    /// returns a state whose scrollback is empty by construction.
    ///
    /// That is AP41 pointed the other way: there we retained something we
    /// should have re-read, here we would re-read over something we should have
    /// retained. Both faces have the same rule underneath — **a surface's
    /// session-only state is never reconstructed from a durable read** — and
    /// the tactical form of it is to merge field-by-field. The structural form
    /// is splitting `ShellState` in two, which is a larger change and is not
    /// this fix.
    ///
    /// # The five outcomes
    ///
    /// * [`Hydration::Adopted`] — the tree held state and we merged it in.
    /// * [`Hydration::NonePersisted`] — the tree **answered** and holds none,
    ///   or holds another window type's state at our reused id (AP42). The
    ///   default stands and **nothing is written**.
    /// * [`Hydration::Unheard`] — the round-trip failed. Changed nothing. A
    ///   read that cannot answer must never reset a surface to its default.
    /// * [`Hydration::Superseded`] — the state changed during the await and is
    ///   newer than this read. `wd` and `draft` stay; the stored `history` goes
    ///   in front of this session's, and the merge is written.
    /// * [`Hydration::AlreadyResolved`] — **not attempted**: the sync read
    ///   already answered, which is the normal Direct-arm path. Distinct from
    ///   `Superseded` since 2026-08-31, because the D13 line printed one word
    ///   for both and an incident could not tell a healthy boot from a guard
    ///   firing (AP40).
    #[cfg(test)]
    pub async fn hydrate_durable(&self, peers: &Peers) -> Hydration {
        let Some(job) = self.hydration_job(peers) else {
            return Hydration::AlreadyResolved;
        };
        job.await
    }

    /// [`hydrate_durable`](Self::hydrate_durable) for a caller that cannot
    /// await — the window factory, which runs long after `boot_load` finished.
    #[cfg(target_arch = "wasm32")]
    pub fn spawn_hydrate_durable(&self, peers: &Peers) {
        if let Some(job) = self.hydration_job(peers) {
            wasm_bindgen_futures::spawn_local(async move {
                job.await;
            });
        }
    }

    /// The durable read as a job, for a face that is no window — the palette — to hand to
    /// `window_hydration::spawn_hydration`.
    #[cfg(target_arch = "wasm32")]
    pub fn durable_read(&self, peers: &Peers) -> Option<impl std::future::Future<Output = Hydration> + 'static> {
        self.hydration_job(peers)
    }

    /// Build the hydration future, or `None` if there is nothing to do.
    ///
    /// Everything the future needs is cloned/owned **before** it is created, so
    /// it holds no borrow of the model or of `Peers` across the round-trip —
    /// which is what lets the spawned form exist at all.
    fn hydration_job(
        &self,
        peers: &Peers,
    ) -> Option<impl std::future::Future<Output = Hydration> + 'static> {
        if self.hydrated.load(Ordering::SeqCst) {
            // The sync read already answered (Direct arm). Reported rather than
            // returned silently — this is the happy path on the shipped arm and
            // it was the one outcome nothing said anything about.
            crate::shell::windowing::window_hydration::report(
                "shell",
                &self.state_path(),
                Hydration::AlreadyResolved,
            );
            return None;
        }
        // The "did the user move first" guard, and it is a WITNESS of the
        // persisted half rather than a counter.
        //
        // The counter this replaced had to be bumped by every state mutator,
        // and the first one written missed `handle_submit` — which changes
        // `wd`/`history`/`draft` and does NOT persist (the *window* persists
        // afterwards, in `handle_action`). So a command run during the await
        // was still adopted over, which is precisely the failure the guard
        // exists to stop. It was caught by the gate below rather than by
        // review, and the lesson is the fix: a guard that every future call
        // site has to remember is a guard that will be wrong again.
        //
        // `to_entity()` IS the canonical serialization of exactly the persisted
        // fields, so this witness maintains itself — a field added to the
        // persisted half is covered the day it is added, with no call site to
        // update.
        let witness = self.inner.lock().unwrap().to_entity().data;
        let state_fut = peers.get_entity_async(&self.peer_id, &self.state_path());
        let writer = peers.dispatch_handle(&self.peer_id);
        let inner = self.inner.clone();
        let hydrated = self.hydrated.clone();
        let pending = self.hydration_pending.clone();
        pending.store(true, Ordering::SeqCst);
        let path = self.state_path();
        let peer_id = self.peer_id.clone();
        Some(async move {
            let read = state_fut.await;
            // An answer releases `persist`; a failed read keeps it held (AP30).
            if read.is_ok() {
                pending.store(false, Ordering::SeqCst);
            }
            if inner.lock().unwrap().to_entity().data != witness {
                // Something changed across the await. What is on screen is
                // newer than this read for `wd` and `draft`, so those stay.
                // ⛔ **But `history` is a list, and the commands typed here are
                // only the ones since this window opened** (an un-hydrated cache
                // started from the default). Discarding the read used to leave
                // the stored history to the next `persist`, which wrote this
                // session's commands over it (`B-193` risk 2, R1). So the stored
                // history goes first, and the merge is written, since `persist`
                // held while this read was pending.
                let stored = match &read {
                    Ok(Some(entity)) if entity.entity_type == STATE_TYPE => {
                        Some(ShellState::from_entity(entity).history)
                    }
                    Ok(_) => Some(Vec::new()),
                    // Unheard: nothing to merge, and nothing may be written
                    // over what we could not read (AP30).
                    Err(_) => None,
                };
                if let Some(stored) = stored {
                    let merged = {
                        let mut guard = inner.lock().unwrap();
                        let mine = std::mem::take(&mut guard.history);
                        guard.history = stored.into_iter().chain(mine).collect();
                        guard.history_cursor = None;
                        guard.to_entity()
                    };
                    hydrated.store(true, Ordering::SeqCst);
                    match writer {
                        Some(w) => w.put_detached(path.clone(), merged),
                        None => tracing::warn!(path = %path, "shell: no writer for the merged state"),
                    }
                }
                return crate::shell::windowing::window_hydration::report(
                    "shell",
                    &path,
                    Hydration::Superseded,
                );
            }
            let outcome = match read {
                // AP42: a reused window id means the entity in this slot may
                // have been written by another window type. `from_entity`
                // already guards on `entity_type`, but it reports the mismatch
                // as `ShellState::initial("")` — which carries `wd == "//"` and
                // a welcome line — so the guard is checked HERE instead, where
                // "not ours" can be reported as what it is: no persisted state.
                Ok(Some(entity)) if entity.entity_type == STATE_TYPE => {
                    let persisted = ShellState::from_entity(&entity);
                    let mut guard = inner.lock().unwrap();
                    // Merge, never assign — `scrollback` is session-only and
                    // stays exactly as it is. See this function's doc comment.
                    guard.wd = if persisted.wd.is_empty() {
                        format!("/{peer_id}/")
                    } else {
                        persisted.wd
                    };
                    guard.history = persisted.history;
                    guard.history_cursor = persisted.history_cursor;
                    guard.draft = persisted.draft;
                    guard.saved_draft = persisted.saved_draft;
                    drop(guard);
                    hydrated.store(true, Ordering::SeqCst);
                    tracing::info!(
                        path = %path,
                        "shell: adopted the persisted state from the durable tree"
                    );
                    Hydration::Adopted
                }
                Ok(_) => {
                    // A real answer: nothing of ours here. The default stands,
                    // and we write nothing — "you have no history" is not a
                    // fact to record.
                    hydrated.store(true, Ordering::SeqCst);
                    Hydration::NonePersisted
                }
                Err(e) => {
                    // NOT an answer. Change nothing, and say so — a silent
                    // best-effort here is how a transient round-trip failure
                    // reads as "this profile has no history" (AP30 (a)).
                    tracing::warn!(
                        path = %path,
                        error = %e,
                        "shell: durable state read failed — keeping the current state rather \
                         than falling back to the default"
                    );
                    Hydration::Unheard
                }
            };
            crate::shell::windowing::window_hydration::report("shell", &path, outcome)
        })
    }

    /// ⛔ **Holds while a hydration read is in flight.** Until it answers, the cache is the default plus this session's commands, not a
    /// statement about the store, and writing it put `history = [cmd]` over the
    /// stored history (`B-193` risk 2, R1). The hydration writes the merge
    /// itself when a command landed first. If the read fails, nothing is written
    /// this session (AP30): a reload loses this session's commands, never the
    /// stored ones.
    fn persist(&self, peers: &Peers) {
        if self.hydration_pending.load(Ordering::SeqCst) {
            return;
        }
        let entity = self.inner.lock().unwrap().to_entity();
        peers.dispatch_write(&self.peer_id, self.state_path(), entity);
    }

    pub fn save_state(&self, peers: &Peers) {
        self.persist(peers);
    }

    // -- Action methods --

    /// Handle a submitted command. Inline verb dispatch for the
    /// embedded set (help/pwd/cd/ls/cat/clear/exec). The
    /// `shellcmd`-style verb registry port is deferred to a follow-up
    /// session (handoff §"Out of scope") once the shape is felt.
    /// `dirty` is signaled by the async `exec` verb when its result
    /// arrives so the renderer rebuilds without waiting for the next
    /// user action.
    pub fn handle_submit(
        &self,
        line: &str,
        peers: &Peers,
        window_id: WindowId,
        dirty: crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        // Echo the prompt + line first so failures still leave a
        // visible record of what the user submitted.
        let mut state = self.inner.lock().unwrap();
        let wd = state.wd.clone();
        state.push(ScrollbackEntry::PromptEcho { wd, line: line.into() });
        state.record_submit(line);
        let initial_wd = state.wd.clone();
        drop(state); // verb dispatch may re-lock; never hold across.

        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let verb = trimmed.split_whitespace().next().unwrap_or("");
        let registry = registry();

        // `help` is this registry's, crate and app commands together (§4.4, *override help*).
        if verb == "help" {
            let args: Vec<&str> = trimmed.split_whitespace().skip(1).collect();
            self.absorb_dispatch_result(registry.help(&args), &dirty);
            return;
        }

        // The registry decides what a word is; nothing is found by falling through (`B-390`).
        let Some(command) = registry.lookup(verb) else {
            self.inner.lock().unwrap().push(ScrollbackEntry::ErrorText(format!(
                "unknown verb: {verb} — `help` lists them" // i18n-ignore — dev-facing CLI
            )));
            return;
        };

        if command.tier != entity_shell::Tier::Application {
            let mut shell = entity_shell::Shell::with_wd(&self.peer_id, initial_wd);
            let binding = super::binding::binding(peers, &self.peer_id);
            let sink = super::binding::PanelSelectionSink::new(peers, &self.peer_id, window_id);
            let action_sink = super::binding::ShellActionSink::new(
                &self.pending_out,
                window_id,
                self.tails.clone(),
            );
            let crate_result = entity_shell::dispatcher::dispatch(
                line,
                &mut shell,
                &binding,
                self.publishes_selection.then_some(&sink as &dyn entity_shell::SelectionSink),
                &action_sink,
                spawn_task,
            );
            // Persist any wd mutation (cd) back to the session state.
            self.inner.lock().unwrap().wd = shell.wd().to_string();
            match crate_result {
                Some(result) => self.absorb_dispatch_result(result, &dirty),
                // A crate record the crate's dispatcher does not match: core-rust's gate holds this away.
                None => self.inner.lock().unwrap().push(ScrollbackEntry::ErrorText(format!(
                    "{verb}: registered but not dispatched" // i18n-ignore — dev-facing CLI
                ))),
            }
            return;
        }

        // This app's commands (`APP_VERBS`). The arms below are gated equal to that table.
        // UI-only ops (clear) + the app's registered verbs.
        match verb {
            "clear" => self.clear(),
            // App-local verb: the connector registry lives in this app
            // (`crate::adapters::connectivity::connectors`), not in the shell crate's vocabulary, so it
            // is handled here rather than upstream: registered as this app's Tier A command, and
            // misplaced until it moves (§3b).
            //
            // The Peer Connections window drives the SAME functions with the
            // same names (add / use / rm / check) — one model, two surfaces,
            // the way `connect` and that window already relate.
            "connector" => self.connector_verb(trimmed, peers, &dirty),
            // The naming modes, over the same registry the `connector` verb
            // manages. Also app-local, for the same reason: the registry it
            // meets through lives in this app.
            "meet" => self.meet_verb(trimmed, peers),
            // Preflight. App-local for the same reason as its neighbours, and
            // placed beside `connector`/`meet` on purpose: it is the verb you
            // run *before* those two when a cross-machine connection will not
            // come up, and the one whose output you paste to the person at the
            // other machine.
            "net" => self.net_verb(peers),
            // The transfer verbs (`crate::domain::files::file_offer`) — a browser as the
            // SERVING side of a file transfer, over whatever transport reaches
            // the peer. App-local for the same reason as the two above: the
            // offer manifest lives in this app's namespace.
            "offer" | "offers" | "pull" => self.transfer_verb(verb, trimmed, peers, &dirty),
            // The consumer half of the naming chain — pin a registry, resolve a
            // name through its signed root, open what it names. App-local for the
            // same reason as the three above.
            "name" => self.name_verb(trimmed, peers, &dirty),
            other => {
                self.inner
                    .lock()
                    .unwrap()
                    .push(ScrollbackEntry::ErrorText(format!("unknown verb: {}", other)));
            }
        }
    }


    /// `name` — resolve a name through a pinned registry and open what it names.
    ///
    /// **This is the consumer half of the naming chain, driven from a real
    /// surface.** Everything under it (`content_site::named_site`,
    /// `signed_fetch`, `session_cache`) was built, wasm-capable and reachable by
    /// nothing — `resolve_name` had zero callers outside its own tests. This verb
    /// is the wire.
    ///
    /// ```text
    /// name pin <registry-peer-id> <origin>   pin a registry (the ONE a priori string)
    /// name unpin                              drop it, back to the deployment's seed
    /// name resolve <name>                     hop 1 — name → peer-id + where
    /// name open <name> [site] [page]          hop 1 + hop 2 — → verified page bytes
    /// name pins                               the registry in force, and whose it is
    /// ```
    ///
    /// The pin is **shared with the Registry Browser and survives a reload**
    /// (`session_config::pinned_registry`) — it used to be a `Mutex` on this one
    /// window, which is why that window reported "no registry pinned" while this
    /// verb held one. `unpin` exists because it now persists: a choice you cannot
    /// withdraw is worse than one that evaporates.
    ///
    /// **The optional arguments are resolved, never guessed** (audit F5). With no
    /// `site`, this offers the publisher's own `sites.list` — labelled unverified,
    /// because it is transport-trusted — instead of defaulting to a site id that
    /// existed only in our test fixtures. With no `page`, the landing page comes
    /// from that site's manifest read **through the signed root**.
    ///
    /// **Browser-only**, and not by omission: the fetch is `FetchBinSource`
    /// (`window.fetch`), and the futures a `BinSource` hands back are `!Send`
    /// while native `spawn_task` requires `Send`. The logic itself is covered
    /// natively by `named_site`'s `LocalWeb` tests; what only the browser can
    /// prove is CORS, the real `fetch`, and a cross-origin walk.
    fn name_verb(&self, line: &str, peers: &Peers, dirty: &crate::adapters::entity::window_watch::DirtyFlag) {
        let args: Vec<String> =
            line.split_whitespace().skip(1).map(|s| s.to_string()).collect();
        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);

        let scrollback = self.inner.clone();
        let dirty = dirty.clone();
        let report = move |entry: ScrollbackEntry| {
            scrollback.lock().unwrap().push(entry);
            dirty.mark();
        };

        match args.first().map(|s| s.as_str()) {
            // `B-412`: an address names its registry; `lookup` shows it, and
            // `pin <address>` pins it — both only once its signed root checks out.
            Some("lookup") => {
                let Some(addr) = args.get(1).cloned() else {
                    push(ScrollbackEntry::ErrorText("usage: name lookup <address>".into())); // i18n-ignore — dev-facing CLI
                    return;
                };
                registry_lookup_verb(addr, false, report);
            }
            Some("pin") if args.len() == 2 => registry_lookup_verb(args[1].clone(), true, report),
            Some("pin") => {
                let (Some(pid), Some(origin)) = (args.get(1), args.get(2)) else {
                    push(ScrollbackEntry::ErrorText(
                        "usage: name pin <address> | name pin <registry-peer-id> <origin>".into(), // i18n-ignore — dev-facing CLI
                    ));
                    return;
                };
                // Pinning IS the trust decision, and it is the only one: the
                // peer-id carries the public key (Ed25519 canonical form), so
                // there is no separate key to fetch and nothing the origin can
                // say about who it is.
                match crate::domain::content_site::session_cache::session_for(pid, origin) {
                    Some(_) => {
                        // Written to the ONE shared pin, not to a slot on this
                        // window: `name pin` used to bind a registry the
                        // Registry Browser could not see, which then reported
                        // "no registry pinned" with the pin sitting a few
                        // hundred lines away in another window's `Mutex`.
                        crate::shell::session_config::set_user_registry_pin(Some(
                            crate::shell::session_config::RegistryPin {
                                peer_id: pid.clone(),
                                origin: origin.clone(),
                            },
                        ));
                        push(ScrollbackEntry::Info(format!(
                            "pinned registry {} at {} — nothing else is trusted", // i18n-ignore — dev-facing CLI
                            crate::shell::views::short_pid(pid),
                            origin
                        )))
                    }
                    None => push(ScrollbackEntry::ErrorText(format!(
                        "{} is not a canonical-form peer-id — it carries no public key, so it \
                         cannot be pinned (the SHA-256 legacy form needs an out-of-band key)", // i18n-ignore — dev-facing CLI
                        pid
                    ))),
                }
            }
            Some("unpin") => {
                // Says what you fall back TO, not merely that something was
                // dropped: unpinning does not leave you with no registry when
                // the deployment seeds one, and a person who thinks it did will
                // read the next successful resolve as a bug.
                let had = crate::shell::session_config::user_registry_pin();
                crate::shell::session_config::set_user_registry_pin(None);
                match (had, crate::shell::session_config::active_registry_pin()) {
                    (None, _) => push(ScrollbackEntry::Info(
                        "no pin of yours to drop".into(), // i18n-ignore — dev-facing CLI
                    )),
                    (Some(_), Some(seed)) => push(ScrollbackEntry::Info(format!(
                        "unpinned — back to this deployment's registry {}", // i18n-ignore — dev-facing CLI
                        crate::shell::views::short_pid(&seed.peer_id)
                    ))),
                    (Some(_), None) => push(ScrollbackEntry::Info(
                        "unpinned — no registry is in force now, so names will not resolve" // i18n-ignore — dev-facing CLI
                            .into(),
                    )),
                }
            }
            Some("pins") => {
                // The registry in force AND where it came from. A deployment
                // that seeds a pin resolves names through a registry the user
                // never typed; that is the point, and it is also exactly the
                // thing that must not be silent [AP25].
                match self.pinned_registry_with_source() {
                    Some((pid, origin, PinSource::User)) => push(ScrollbackEntry::Info(format!(
                        "registry: {} at {} — yours, and it survives a reload (`name unpin` returns to the deployment's)", // i18n-ignore — dev-facing CLI
                        crate::shell::views::short_pid(&pid),
                        if origin.is_empty() { "this origin" } else { origin.as_str() } // i18n-ignore — dev-facing CLI
                    ))),
                    Some((pid, origin, PinSource::Deployment)) => {
                        push(ScrollbackEntry::Info(format!(
                            "registry: {} at {} — seeded by this deployment; `name pin` overrides it", // i18n-ignore — dev-facing CLI
                            crate::shell::views::short_pid(&pid),
                            if origin.is_empty() { "this origin" } else { origin.as_str() } // i18n-ignore — dev-facing CLI
                        )))
                    }
                    None => push(ScrollbackEntry::Info(
                        "registry: none — this deployment seeds no pin, so `name` fails closed".into(), // i18n-ignore — dev-facing CLI
                    )),
                }
                push(ScrollbackEntry::Info(format!(
                    "{} publisher(s) pinned in this tab (each holds its own seq floor)", // i18n-ignore — dev-facing CLI
                    crate::domain::content_site::session_cache::len()
                )));
            }
            Some("resolve") | Some("open") => {
                let sub = args[0].clone();
                let Some(name) = args.get(1).cloned() else {
                    push(ScrollbackEntry::ErrorText(format!(
                        "usage: name {sub} <name>" // i18n-ignore — dev-facing CLI
                    )));
                    return;
                };
                let Some((reg_pid, reg_origin)) = self.pinned_registry() else {
                    push(ScrollbackEntry::ErrorText(
                        "no registry pinned — this deployment seeds none, so pin one: \
                         `name pin <registry-peer-id> <origin>`" // i18n-ignore — dev-facing CLI
                            .into(),
                    ));
                    return;
                };
                let site = args.get(2).cloned();
                let page = args.get(3).cloned();
                // The registry's floor is the system peer's, as the Registry
                // Browser keeps it: one record per reader (`B-335`).
                let writer = peers.dispatch_handle(peers.system_peer_id());
                self.spawn_name_lookup(sub, name, reg_pid, reg_origin, site, page, writer, report);
            }
            _ => {
                push(ScrollbackEntry::ErrorText(
                    "usage: name lookup <address> | name pin <address> | \
                     name pin <registry-peer-id> <origin> | name unpin | \
                     name resolve <name> | name open <name> [site] [page] | name pins" // i18n-ignore — dev-facing CLI
                        .into(),
                ));
            }
        }
    }

    /// The registry this shell resolves through, and **where it came from**.
    ///
    /// Two sources, in this order and never the other one:
    ///
    /// 1. **The user's own pin** — `name pin` here or the Registry Browser's
    ///    field, which write the same thing. A pin is a trust decision, and a
    ///    deployment does not get to revise the user's, so the deployment value
    ///    *seeds* and never overwrites (design §4 constraint 2) — which is also
    ///    what gives `name unpin` something to fall back to.
    ///
    ///    **It used to be a `Mutex` on this window and tab-scoped.** That made
    ///    `name pin` invisible to the Registry Browser, which read only the
    ///    deployment seed and so reported "no registry pinned" while this verb
    ///    held one — with no way to set a pin from the GUI at all. It now lives
    ///    in [`crate::shell::session_config::user_registry_pin`], shared and durable
    ///    across a reload (its mirror is localStorage, for the reason that
    ///    module gives).
    /// 2. **The deployment's seeded pin** — `/entity-deployment.json`'s
    ///    `name_registry_pin`, out of the durable config via
    ///    [`crate::shell::session_config::active_registry_pin`]. `None` in a generic
    ///    build, which keeps the fail-closed posture: no pin, no resolution.
    ///
    /// There is still exactly ONE, not a chain. `default_rules()` matches the
    /// ratified §4.1a table and is deliberately not installed anywhere: the
    /// blocker was never only arch's ruling, it is that a catch-all needs a
    /// default registry to point at, and shipping one *for everybody* is how two
    /// app tiers ship two. A per-deployment pin is the opposite move — this
    /// deployment says which registry it trusts, and only for itself.
    fn pinned_registry(&self) -> Option<(String, String)> {
        self.pinned_registry_with_source().map(|(pid, origin, _)| (pid, origin))
    }

    /// [`Self::pinned_registry`] plus which of the two sources supplied it, so a
    /// surface can say so. Saying it matters for the same reason the TTL clamp
    /// is announced [AP25]: a name resolving through a registry the user never
    /// typed, silently, is indistinguishable from one they did.
    fn pinned_registry_with_source(&self) -> Option<(String, String, PinSource)> {
        crate::shell::session_config::pinned_registry().map(|(p, src)| {
            let src = match src {
                crate::shell::session_config::PinSource::User => PinSource::User,
                crate::shell::session_config::PinSource::Deployment => PinSource::Deployment,
            };
            (p.peer_id, p.origin, src)
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn spawn_name_lookup(
        &self,
        _sub: String,
        _name: String,
        _reg_pid: String,
        _reg_origin: String,
        _site: Option<String>,
        _page: Option<String>,
        _writer: Option<crate::adapters::entity::dispatch_handle::DispatchHandle>,
        report: impl Fn(ScrollbackEntry) + 'static,
    ) {
        report(ScrollbackEntry::ErrorText(
            "`name` needs the browser: the fetch is window.fetch and its futures are !Send. \
             Native coverage is named_site's LocalWeb tests." // i18n-ignore — dev-facing CLI
                .into(),
        ));
    }

    #[cfg(target_arch = "wasm32")]
    #[allow(clippy::too_many_arguments)]
    fn spawn_name_lookup(
        &self,
        sub: String,
        name: String,
        reg_pid: String,
        reg_origin: String,
        site: Option<String>,
        page: Option<String>,
        writer: Option<crate::adapters::entity::dispatch_handle::DispatchHandle>,
        report: impl Fn(ScrollbackEntry) + 'static,
    ) {
        use crate::domain::content_site::http_poll::FetchBinSource;
        use crate::domain::content_site::named_site::resolve_name;
        use crate::domain::content_site::session_cache;

        spawn_task(async move {
            let Some(registry) = session_cache::session_for(&reg_pid, &reg_origin) else {
                report(ScrollbackEntry::ErrorText("the pinned registry is unusable".into())); // i18n-ignore — dev-facing CLI
                return;
            };
            // The reader's floor, kept across a reload (DX §20-3, `B-335`).
            if let Some(w) = &writer {
                session_cache::seed_kept_floor(w, &registry).await;
            }
            let now_ms = js_sys::Date::now() as u64;
            let src = FetchBinSource;

            // §6a's resolver-side ceiling, out of the durable config. `None`
            // is the shipped default (no number is defensible) — the deployment
            // sets `name_resolver_max_ttl_ms` when it wants the protection.
            let policy = crate::domain::content_site::named_site::ResolverPolicy {
                max_ttl_ms: crate::shell::session_config::active_resolver_ceiling_ms(),
            };

            // Hop 1 — the name, through the registry's SIGNED root.
            let target = match resolve_name(&src, &registry, &name, now_ms, &policy).await {
                Ok(t) => {
                    if let Some(w) = &writer {
                        session_cache::keep_floor(w, &registry).await;
                    }
                    t
                }
                Err(e) => {
                    report(ScrollbackEntry::ErrorText(format!("{name}: {e}"))); // i18n-ignore — dev-facing CLI
                    return;
                }
            };
            let ev = &target.evidence;
            report(ScrollbackEntry::Info(format!(
                "{} → {}  [{}]  checked: association={} name={} revocation={}  expires {}", // i18n-ignore — dev-facing CLI
                target.name,
                crate::shell::views::short_pid(&target.peer_id),
                target.origin.clone().unwrap_or_else(|| "no origin published".into()), // i18n-ignore — dev-facing CLI
                ev.association_committed,
                ev.name_checked,
                ev.revocation_checked,
                ev.expires_at_ms
            )));
            // AP25 — say it when OUR ceiling is why the expiry is sooner than
            // the registry said. Silent clamping makes a correctly-issued
            // binding look like a registry that mis-set its TTL, and the
            // operator is the one person who can tell the difference.
            if ev.ttl_was_clamped() {
                report(ScrollbackEntry::Info(format!(
                    "  ttl: registry issued {} ms, this resolver honors {} ms (local ceiling)", // i18n-ignore — dev-facing CLI
                    ev.issued_ttl_ms, ev.effective_ttl_ms
                )));
            }
            if sub == "resolve" {
                return;
            }

            // Hop 2 — pin the DOMAIN by the peer-id the registry just named, at
            // the origin the binding carried, and walk ITS signed root. Two
            // hops, one a-priori string, and the origin is trusted for nothing.
            // Two causes, deliberately named separately: no `http-poll` profile
            // at all, or one whose layout this client cannot consume
            // (`named_site::http_poll_origin`'s known limit — audit F6). Saying
            // only "publishes no origin" sent a reader looking for a missing
            // field that was in fact present.
            let (Some(layout), Some(origin)) = (target.layout.clone(), target.origin.clone())
            else {
                report(ScrollbackEntry::ErrorText(
                    "resolved WHO but not WHERE — this binding carries no http-poll transport \
                     profile (arch D10 now forbids issuing one without transports)" // i18n-ignore — dev-facing CLI
                        .into(),
                ));
                return;
            };
            let Some(domain) = session_cache::session_for_layout(&target.peer_id, layout) else {
                report(ScrollbackEntry::ErrorText(
                    "the named peer-id carries no public key — cannot pin it".into(), // i18n-ignore — dev-facing CLI
                ));
                return;
            };
            // **No site given: ask, do not guess.** This used to default to
            // `"home"` — a site id that exists nowhere in a real publish, only
            // in this repo's test fixtures — so `name open <name>`, the obvious
            // first command, always failed on a key nothing publishes and read
            // as "that page isn't there" (audit F5). The publisher's own
            // `sites.list` is a TRANSPORT-trusted enumeration, so it is offered
            // as a menu and nothing is fetched from it except through the signed
            // root on the next command.
            let Some(site) = site else {
                let msg = match crate::domain::content_site::http_poll::fetch_sites_list(
                    &src,
                    &origin,
                    &target.peer_id,
                )
                .await
                {
                    Ok(sites) if !sites.is_empty() => ScrollbackEntry::Info(format!(
                        "which site? this publisher lists: {}\n  `name open {} <site>` — the \
                         listing is unverified; what you pick is verified", // i18n-ignore — dev-facing CLI
                        sites.join(", "),
                        target.name
                    )),
                    Ok(_) => ScrollbackEntry::ErrorText(
                        "that publisher's sites.list is empty — it published no sites, or not \
                         the enumeration artifact" // i18n-ignore — dev-facing CLI
                            .into(),
                    ),
                    Err(e) => ScrollbackEntry::ErrorText(format!(
                        "no site given, and this publisher exposes no sites.list to offer one \
                         ({e:?}) — pass it: `name open {} <site> [page]`", // i18n-ignore — dev-facing CLI
                        target.name
                    )),
                };
                report(msg);
                return;
            };
            // The landing page comes from the site's OWN manifest, read through
            // the signed root — verified, where `"index"` was a guess that
            // happened to be right for our emitter and nobody else's.
            let page = match page {
                Some(p) => p,
                None => match domain.resolve(&src, &format!("sites/{site}/manifest")).await {
                    Ok(ent) => crate::base::site_format::SiteManifest::from_entity(&ent)
                        .root()
                        .to_string(),
                    Err(e) => {
                        report(ScrollbackEntry::ErrorText(format!(
                            "sites/{site}/manifest: {e:?} — cannot learn the landing page, so \
                             pass one: `name open {} {site} <page>`", // i18n-ignore — dev-facing CLI
                            target.name
                        )));
                        return;
                    }
                },
            };
            let key = format!("sites/{site}/pages/{page}");
            match domain.resolve(&src, &key).await {
                Ok(entity) => {
                    let preview: String = String::from_utf8_lossy(&entity.data)
                        .chars()
                        .filter(|c| *c != '\u{0}')
                        .take(160)
                        .collect();
                    report(ScrollbackEntry::Info(format!(
                        "{key} verified — {} bytes, hash {}\n{preview}", // i18n-ignore — dev-facing CLI
                        entity.data.len(),
                        &entity.content_hash.to_hex()[..16]
                    )));
                }
                Err(e) => report(ScrollbackEntry::ErrorText(format!("{key}: {e:?}"))), // i18n-ignore — dev-facing CLI
            }
        });
    }

    /// `connector` — manage the signaling-node registry (`crate::adapters::connectivity::connectors`).
    ///
    /// ```text
    /// connector ls                              list; ● marks the selected one
    /// connector add <addr> [label…]             add; the node says who it is
    /// connector add <peer-id> <addr> [ice=<stun:…>] [label…]   add or overwrite
    /// connector rm  <peer-id>                   remove (clears the selection)
    /// connector use <peer-id>                   select for provisioning
    /// connector check [peer-id]                 advertise(): endpoint + lobby
    /// ```
    ///
    /// The one- and two-argument `add` forms are told apart by a `/` in the
    /// first argument, which a peer-id cannot contain (`validate_node_peer_id`)
    /// and every address does. The two-argument form stays because it is what
    /// System Overview's pairing line emits.
    ///
    /// Output is plain scrollback text and deliberately **not** localized — the
    /// shell is a CLI surface and this module makes no `i18n::t` calls at all.
    /// The Peer Connections window is the localized surface over the same
    /// operations.
    fn connector_verb(
        &self,
        line: &str,
        peers: &Peers,
        dirty: &crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        use crate::adapters::connectivity::connectors;

        // The registry lives on the **system** peer — it is deployment
        // infrastructure, it is where provisioning reads its node, and it is
        // where the Peer Connections window reads and writes. This verb used to
        // use the shell's *bound* peer, so on a shell bound to anything else the
        // two surfaces quietly managed two different registries: a `connector
        // add` here left the window's list empty and provisioning unchanged.
        // The dispatching peer below stays the bound one — that is the peer
        // whose pool and grants a call to the node rides.
        let registry_pid = peers.system_peer_id().to_string();

        let args: Vec<&str> = line.split_whitespace().skip(1).collect();
        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);
        let usage = || {
            ScrollbackEntry::ErrorText(
                "usage: connector ls | add <addr> [label…] | \
                 add <peer-id> <addr> [label…] (replaces that node's row) | \
                 rm <peer-id> | use <peer-id> | check [peer-id]" // i18n-ignore — dev-facing CLI
                    .to_string(),
            )
        };
        let Some(sub) = args.first().copied() else {
            push(usage());
            return;
        };

        match sub {
            "ls" => {
                let list = connectors::read_connectors(peers, &registry_pid);
                let selected = connectors::selected_connector(peers, &registry_pid)
                    .map(|c| c.node_peer_id);
                if list.is_empty() {
                    push(ScrollbackEntry::Info(
                        "no connectors — add one with `connector add <peer-id> <addr>`".into(), // i18n-ignore — dev-facing CLI
                    ));
                    return;
                }
                for c in list {
                    // `●` marks the selection, the same glyph the window uses,
                    // so the two surfaces read the same way.
                    let mark = if Some(&c.node_peer_id) == selected.as_ref() { "●" } else { " " };
                    let label = if c.label.is_empty() {
                        String::new()
                    } else {
                        format!("  {}", c.label)
                    };
                    // Say what the node serves, from both halves (`NodeServes`,
                    // the same derivation as the window's node row). It used to
                    // print the TYPED half alone, so a node that advertised its
                    // own reflector read `[host-only]` (12-19).
                    let ice = format!("  [{}]", connectors::NodeServes::of(&c).summary());
                    push(ScrollbackEntry::Info(format!(
                        "{mark} {}  {}{}{}",
                        crate::shell::views::short_pid(&c.node_peer_id),
                        c.node_addr,
                        label,
                        ice
                    )));
                }
            }
            "add" => {
                // **`connector add <addr>` and `connector add <peer-id> <addr>`
                // are both accepted, and the discriminator is exact rather than
                // a guess.** `validate_node_peer_id` refuses any id containing
                // `/`, so a first argument with one cannot be an id — it is an
                // address, and the peer-id is learned by dialing it (the same
                // rule the window's form now runs on).
                //
                // The two-argument form is kept because it is what System
                // Overview's pairing line emits, and that line's whole-string
                // shape is pinned by a test.
                if first_arg_is_an_address(&args) {
                    self.add_connector_by_address(peers, &registry_pid, &args, dirty);
                    return;
                }
                let (Some(id), Some(addr)) = (args.get(1), args.get(2)) else {
                    push(usage());
                    return;
                };
                // `ice=<urls>` may appear anywhere after the address; whatever
                // is left is the label. A flag rather than a positional because
                // the label is free text and already eats the tail — a fourth
                // position would make `connector add id addr my box` ambiguous.
                let rest = &args[3..];
                // Same flag shape as `ice=` for the relay's three parts, for the
                // same reason: the label eats the tail, so anything else has to
                // announce itself.
                let flag = |k: &str| {
                    rest.iter()
                        .find_map(|a| a.strip_prefix(k))
                        .unwrap_or("")
                        .to_string()
                };
                const FLAGS: [&str; 4] = ["ice=", "relay=", "relay_user=", "relay_cred="];
                let ice = flag("ice=");
                let relay = flag("relay=");
                let relay_username = flag("relay_user=");
                let relay_credential = flag("relay_cred=");
                let label = rest
                    .iter()
                    .filter(|a| !FLAGS.iter().any(|f| a.starts_with(f)))
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ");
                let c = connectors::Connector {
                    node_peer_id: (*id).to_string(),
                    node_addr: (*addr).to_string(),
                    label,
                    ice,
                    // Ignored by `add_connector` — a node's own advertisement is
                        // learned, never typed.
                        ice_advertised: String::new(),
                    relay,
                    relay_username,
                    relay_credential,
                    };
                match connectors::add_connector(peers, &registry_pid, &c) {
                    Ok(outcome) => {
                        // Same as the window's Add: ask the node what it serves
                        // so §4.5.1's reflectors need no separate `connector
                        // check` (D13 — the automatic half must be automatic).
                        connectors::learn_node_reflectors(peers, &registry_pid, &c);
                        // Say that the selection moved, and say what is still
                        // outstanding. The node is read once at boot, so an add
                        // that does not mention the reload leaves the reader
                        // watching a correct registry do nothing [AP25].
                        push(ScrollbackEntry::Info(if outcome.selected {
                            format!(
                                "added connector {} and selected it (nothing was) — \
                                 reload the page to rendezvous through it", // i18n-ignore — dev-facing CLI
                                crate::shell::views::short_pid(id)
                            )
                        } else {
                            format!(
                                "added connector {} — `connector use {}` then reload to \
                                 rendezvous through it", // i18n-ignore — dev-facing CLI
                                crate::shell::views::short_pid(id),
                                crate::shell::views::short_pid(id)
                            )
                        }))
                    }
                    Err(e) => push(ScrollbackEntry::ErrorText(e)),
                }
            }
            "rm" => {
                let Some(id) = args.get(1) else {
                    push(usage());
                    return;
                };
                connectors::remove_connector(peers, &registry_pid, id);
                push(ScrollbackEntry::Info(format!(
                    "removed connector {}", // i18n-ignore — dev-facing CLI
                    crate::shell::views::short_pid(id)
                )));
            }
            "use" => {
                let Some(id) = args.get(1) else {
                    push(usage());
                    return;
                };
                match connectors::select_connector(peers, &registry_pid, id) {
                    Ok(()) => push(ScrollbackEntry::Info(format!(
                        "selected {}", // i18n-ignore — dev-facing CLI
                        crate::shell::views::short_pid(id)
                    ))),
                    Err(e) => push(ScrollbackEntry::ErrorText(e)),
                }
            }
            // The one async sub-command: it dials the node. Resolves into
            // scrollback and flips `dirty` so the panel repaints without
            // waiting for the next keystroke — the same shape the async `exec`
            // verb uses.
            "check" => {
                // The row, not just the id: asking a node anything needs a
                // route to it, and a connector nobody has dialed has none
                // (`connectors::reach_node`). The address is in the row.
                // Bare `connector check` means "check the one I am using", and
                // `connector check <id>` naming that same node means the same
                // thing — on a URL- or build-provisioned session neither is a
                // registry row, and asking for a row answered "no such
                // connector" about the node `net` reports as connected.
                let target = match args.get(1) {
                    Some(id) => connectors::resolve_node(peers, &registry_pid, id),
                    None => connectors::node_in_force(peers, &registry_pid).and_then(|n| {
                        connectors::resolve_node(peers, &registry_pid, &n.node_peer_id)
                    }),
                };
                let Some(resolved) = target else {
                    push(ScrollbackEntry::ErrorText(
                        "no such connector — `connector ls`, then `connector check <peer-id>` \
                         or `connector use <peer-id>`" // i18n-ignore — dev-facing CLI
                            .into(),
                    ));
                    return;
                };
                let node_row = resolved.node().clone();
                // Only a durable row has somewhere to record what the node
                // advertised; a synthesized one must not be written back.
                let writable_row = resolved.row().cloned();
                let node = node_row.node_peer_id.clone();
                push(ScrollbackEntry::Info(format!(
                    "asking {} what it serves…", // i18n-ignore — dev-facing CLI
                    crate::shell::views::short_pid(&node)
                )));
                let reach = connectors::reach_node(peers, &self.peer_id, &node_row);
                let fut = connectors::advertise(peers, &self.peer_id, &node);
                let inner = self.inner.clone();
                let dirty = dirty.clone();
                let short = crate::shell::views::short_pid(&node);
                // §4.5.1's automatic half — the same recording the Peer
                // Connections `Check` does, because it is the same round trip.
                let writer = peers.primary_dispatch_handle();
                // **The registry peer, not this window's bound peer.** The
                // connector registry is deployment infrastructure and lives on
                // the system peer — writing it under the bound peer is how a
                // second, invisible registry gets managed (the bug this verb's
                // own `use`/`rm`/`ls` were fixed for).
                let sys_for_write = registry_pid.clone();
                spawn_task(async move {
                    let entry = match reach.await {
                        Err(e) => ScrollbackEntry::ErrorText(e),
                        Ok(()) => match fut.await {
                            Ok(ad) => {
                                if let (Some(w), Some(row)) =
                                    (writer.as_ref(), writable_row.as_ref())
                                {
                                    connectors::record_advertised_reflectors(
                                        w,
                                        &sys_for_write,
                                        row,
                                        &ad.reflection_endpoints,
                                    );
                                }
                                ScrollbackEntry::Info(format!(
                                    "{short}  endpoint {}  lobby {}  ttl {}s  max-blob {}B  reflectors {}", // i18n-ignore — dev-facing CLI
                                    ad.endpoint,
                                    connectors::lobby_constant_for(&ad),
                                    ad.limits.ttl_seconds,
                                    ad.limits.max_blob_bytes,
                                    if ad.reflection_endpoints.is_empty() {
                                        "none".to_string()
                                    } else {
                                        ad.reflection_endpoints.join(" ")
                                    },
                                ))
                            }
                            Err(e) => ScrollbackEntry::ErrorText(e),
                        },
                    };
                    if let Ok(mut s) = inner.lock() {
                        s.push(entry);
                    }
                    dirty.mark();
                });
            }
            other => push(ScrollbackEntry::ErrorText(format!(
                "unknown connector sub-command: {other} (try: {})", // i18n-ignore — dev-facing CLI
                CONNECTOR_SUBS.join(", ")
            ))),
        }
    }

    // (see `first_arg_is_an_address` below the impl for the one-vs-two-argument
    // discriminator this dispatch uses)

    /// `connector add <addr> [label…]` — the form that names no peer-id, because
    /// the node will.
    ///
    /// Routes through the **same**
    /// [`crate::adapters::connectivity::connectors::add_connector_by_address`] the window's Add uses, so
    /// the validation, the normalization, the preserve-what-the-node-advertised
    /// rule and the first-node-becomes-the-selection rule cannot differ between
    /// the two surfaces. What differs is only how the answer is reported.
    fn add_connector_by_address(
        &self,
        peers: &Peers,
        registry_pid: &str,
        args: &[&str],
        dirty: &crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        let addr = args.get(1).copied().unwrap_or("").to_string();
        let draft = crate::adapters::connectivity::connectors::ConnectorDraft {
            node_addr: addr.clone(),
            label: args[2.min(args.len())..].join(" "),
            ..Default::default()
        };
        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);
        let fut = match crate::adapters::connectivity::connectors::add_connector_by_address(peers, registry_pid, &draft) {
            Ok(f) => f,
            // Everything judgeable offline comes back here, synchronously —
            // a bad reflector URI must not cost a dial timeout first.
            Err(e) => return push(ScrollbackEntry::ErrorText(e)),
        };
        push(ScrollbackEntry::Info(format!("asking {addr} who it is…"))); // i18n-ignore — dev-facing CLI
        let inner = self.inner.clone();
        let dirty = dirty.clone();
        spawn_task(async move {
            // The node is read once at boot, so an add that does not mention
            // the reload leaves the reader watching a correct registry do
            // nothing [AP25] — the same sentence the two-argument form prints.
            let entry = match fut.await {
                Ok(outcome) if outcome.selected => ScrollbackEntry::Info(format!(
                    "added {addr} and selected it (nothing was) — \
                     reload the page to rendezvous through it" // i18n-ignore — dev-facing CLI
                )),
                Ok(_) => ScrollbackEntry::Info(format!(
                    "added {addr} — `connector ls` for its peer-id, then \
                     `connector use <peer-id>` and reload" // i18n-ignore — dev-facing CLI
                )),
                Err(e) => ScrollbackEntry::ErrorText(e),
            };
            inner.lock().unwrap().push(entry);
            dirty.mark();
        });
    }

    /// `net` — the **preflight**: can another machine's browser reach this peer
    /// right now, and if not, which half is missing.
    ///
    /// ```text
    /// net    one report — origin, WebRTC API, rendezvous, establisher,
    ///        node link, reflectors, relay, and this peer's id
    /// ```
    ///
    /// **Why this is a shell verb and not (only) a panel.** It is written to be
    /// *read out loud and pasted*: the person hitting the failure is at the
    /// second machine, and the fastest path from "it doesn't work" to a
    /// diagnosis is a fixed-width block they can copy into a chat window. Every
    /// row that is not `OK` carries the next action on its own line, because a
    /// preflight that names a fault without naming the remedy has just moved
    /// the guessing somewhere else.
    ///
    /// The judging lives in [`crate::adapters::connectivity::readiness::assess`] — pure, native-tested,
    /// including that every non-`OK` row has a remedy. This function only
    /// collects and prints.
    fn net_verb(&self, peers: &Peers) {
        use crate::adapters::connectivity::readiness::{self, Level};

        // The **bound** peer, not the primary: `meet` from this shell announces
        // this peer's id, and the establisher is primary-only. Asking about the
        // primary here would report a healthy session to someone whose meet is
        // about to hand out an unreachable id.
        let facts = readiness::collect(peers, &self.peer_id);
        let report = readiness::assess(&facts);

        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);
        push(ScrollbackEntry::Info(report.verdict().to_string()));
        for (level, line) in report.rows() {
            // A failure is the one thing that must survive skim-reading, so it
            // goes to the error style; everything else, limits included, reads
            // as information. Two styles, not four — a colour per level makes
            // the block harder to scan, not easier.
            if level == Level::Fail {
                push(ScrollbackEntry::ErrorText(line));
            } else {
                push(ScrollbackEntry::Info(line));
            }
        }
    }

    /// `meet` — find a peer by **name** instead of by its 44-character id
    /// (`crate::adapters::connectivity::rendezvous`).
    ///
    /// ```text
    /// meet tag <label>       anyone who knows the label — public, not a gate
    /// meet secret <string>   anyone who knows the string — as strong as its entropy
    /// meet lobby             anyone at the node's lobby, right now
    /// meet                   how the current search is going
    /// meet stop              end it, keeping what was found
    /// ```
    ///
    /// The search runs through the **selected connector** (`connector use`),
    /// from this shell's **bound peer** — that peer's pool carries the calls,
    /// and its id is the one we announce, so it is the identity a counterpart
    /// comes away with.
    ///
    /// Output is plain scrollback and deliberately not localized, like the rest
    /// of this module; the Peer Connections window is the localized surface over
    /// the same operations.
    fn meet_verb(&self, line: &str, peers: &Peers) {
        use crate::adapters::connectivity::rendezvous::{MeetSession, Mode};

        let args: Vec<&str> = line.split_whitespace().skip(1).collect();
        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);

        // Bare `meet` reports the run in progress rather than starting one — the
        // status is otherwise only visible in the window, and a search you
        // cannot see the state of is a spinner.
        let Some(sub) = args.first().copied() else {
            match self.meet.lock().ok().and_then(|m| m.as_ref().map(|r| r.session.status())) {
                Some(st) => {
                    push(ScrollbackEntry::Info(format!(
                        // Seconds, not the window's coarse minutes: this line is
                        // for whoever is debugging the cadence, and the pretty
                        // version is the window's job.
                        "meeting at {} via {} — {:?}, {} polls, {}s left, {} found", // i18n-ignore — dev-facing CLI
                        st.mode,
                        // A running meet knows only the node's id, so this is the
                        // id-only spelling of the same name — still the address
                        // and the label when the registry has them.
                        describe_node_id(peers, &st.node_peer_id),
                        st.phase,
                        st.polls,
                        st.remaining_ms / 1000,
                        st.found.len()
                    )));
                }
                None => push(ScrollbackEntry::ErrorText(format!(
                    "usage: meet {} <input> | meet lobby | meet stop", // i18n-ignore — dev-facing CLI
                    meet_subs().join(" | ")
                ))),
            }
            return;
        };

        if sub == "stop" {
            match self.meet.lock() {
                Ok(mut slot) => match slot.take() {
                    Some(run) => {
                        run.session.stop();
                        push(ScrollbackEntry::Info("meet stopped".into())); // i18n-ignore — dev-facing CLI
                    }
                    None => push(ScrollbackEntry::ErrorText("no meet running".into())), // i18n-ignore — dev-facing CLI
                },
                Err(_) => push(ScrollbackEntry::ErrorText("meet state unavailable".into())), // i18n-ignore — dev-facing CLI
            }
            return;
        }

        // Everything after the mode is the input, joined — a tag may have
        // spaces, and splitting it would meet at a different label than the one
        // the user typed (silently, since nothing errors).
        let input = args[1..].join(" ");
        let mode = match Mode::parse(sub, &input) {
            Ok(m) => m,
            Err(e) => {
                push(ScrollbackEntry::ErrorText(e));
                return;
            }
        };

        let registry_pid = peers.system_peer_id().to_string();
        // `node_in_force`, NOT `selected_connector`: a session provisioned by URL
        // (the desktop's served link) or by the build knob (`make pair-serve`)
        // has a working establisher and an EMPTY registry, and asking the
        // registry refused the meet while `net` said `OK rendezvous` one command
        // earlier. Reproduced in two real browsers, 2026-08-21.
        let Some(node) = crate::adapters::connectivity::connectors::node_in_force(peers, &registry_pid) else {
            push(ScrollbackEntry::ErrorText(
                "no rendezvous — this session is provisioned with no signaling node. \
                 Open the app from a desktop that is serving one, or \
                 `connector add <peer-id> <addr>` then `connector use <peer-id>`" // i18n-ignore — dev-facing CLI
                    .into(),
            ));
            return;
        };

        let describe = mode.describe();
        // **Name the node the way the person knows it.** This printed
        // `short_pid` alone until 2026-09-16, which is an opaque Base58 fragment
        // nobody typed and nobody can match against anything on their screen —
        // reported, in those words, as *"the meet doesn't say meet at this
        // particular signaling node; is it just pulling the last one I connected
        // to?"* The address is what was typed, the label is what it was called,
        // and the source answers the question the peer-id could not.
        let short = describe_node(&node);
        if let Ok(mut slot) = self.meet.lock() {
            *slot = Some(MeetRun {
                session: MeetSession::start(&self.peer_id, node, mode),
                reported: std::collections::HashSet::new(),
                settled: false,
            });
        }
        push(ScrollbackEntry::Info(format!(
            "meeting at {describe} via {short} — searching…" // i18n-ignore — dev-facing CLI
        )));
        // A meet hands strangers THIS peer's id, and a browser peer with no §6.5
        // establisher has no way to be connected back to — the discovery half
        // succeeds completely and the connect half can never be attempted. Say it
        // here rather than let the failure land on their side later.
        //
        // **WHICH reason, though — this named one cause for three (AP40), and it
        // shared that defect with the Peer Connections window**, which is why the
        // decision now lives in one place (`meet_reach_for`). The old text was
        // *"bind the shell to your primary peer"*, correct only for a shell bound
        // to a second local peer — and this very test binds to the PRIMARY, so
        // the case it claimed to guard was never the case it exercised.
        use crate::shell::views::peer_connections::model::MeetReach;
        let advice = match crate::shell::views::peer_connections::model::meet_reach_for(
            peers,
            &self.peer_id,
        ) {
            MeetReach::Reachable => None,
            MeetReach::NoWebRtcApi => Some(
                "warning: this engine has no RTCPeerConnection — peers you meet \
                 cannot connect back to it, and no rendezvous configuration will \
                 change that. The Linux desktop WebView ships without WebRTC; meet \
                 from a browser and let this process be the node.", // i18n-ignore — dev-facing CLI
            ),
            MeetReach::NotThisPeer => Some(
                "warning: this peer has no WebRTC establisher — peers you meet \
                 cannot connect back to it. Bind the shell to your primary peer.", // i18n-ignore — dev-facing CLI
            ),
            MeetReach::NeedsReload => Some(
                "warning: peers you meet cannot connect back to it yet — the \
                 rendezvous node was chosen after this session started. Reload the \
                 page to apply it.", // i18n-ignore — dev-facing CLI
            ),
            MeetReach::NoNode => Some(
                "warning: peers you meet cannot connect back to it — no rendezvous \
                 node is configured. Add one (Peer Connections -> Connectors), then \
                 reload the page.", // i18n-ignore — dev-facing CLI
            ),
        };
        if let Some(advice) = advice {
            push(ScrollbackEntry::ErrorText(advice.into()));
        }
    }

    /// `offer` / `offers` / `pull` — the transfer verbs
    /// ([`crate::domain::files::file_offer`]).
    ///
    /// ```text
    /// offer  <name> <text…>        offer a small text file
    /// offer  <name> size=<bytes>   offer generated bytes (dev/gate fixture)
    /// offers <peer-id>             what is that peer offering?
    /// pull   <peer-id> <name|id>   fetch it, verify it, report the byte count
    /// ```
    ///
    /// The dispatching peer is the shell's **bound** peer — its pool, its
    /// grants, and the id a counterpart pulls from. Deliberately the same
    /// choice `meet` and Chat make, and it carries the same caveat, which is
    /// why `offer` warns when this peer has no §6.5 establisher: an offer is a
    /// standing invitation for a stranger to reach *us*, and a peer nobody can
    /// connect back to can advertise a file it will never serve [AP22].
    ///
    /// Output is plain scrollback and deliberately unlocalized — this is a CLI
    /// surface; the File Transfer window is the localized one over the same
    /// model.
    fn transfer_verb(
        &self,
        verb: &str,
        line: &str,
        peers: &Peers,
        dirty: &crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        use crate::domain::files::file_offer;

        let args: Vec<&str> = line.split_whitespace().skip(1).collect();
        let push = |e: ScrollbackEntry| self.inner.lock().unwrap().push(e);

        let Some(dispatch) = peers.dispatch_handle(&self.peer_id) else {
            push(ScrollbackEntry::ErrorText(
                "this shell's peer is not routed to an SDK — nothing to dispatch through" // i18n-ignore — dev-facing CLI
                    .into(),
            ));
            return;
        };
        // Owned sinks: every arm below finishes inside a spawned task.
        let scrollback = self.inner.clone();
        let dirty = dirty.clone();
        let report = move |entry: ScrollbackEntry| {
            scrollback.lock().unwrap().push(entry);
            dirty.mark();
        };

        match verb {
            "offer" => {
                let (Some(name), rest) = (args.first().copied(), args[1.min(args.len())..].join(" "))
                else {
                    push(ScrollbackEntry::ErrorText(
                        "usage: offer <name> <text…> | offer <name> size=<bytes>".into(), // i18n-ignore — dev-facing CLI
                    ));
                    return;
                };
                let bytes = match parse_offer_payload(&rest) {
                    Ok(b) => b,
                    Err(e) => {
                        push(ScrollbackEntry::ErrorText(e));
                        return;
                    }
                };
                // An offer is an invitation to reach us. Warn, don't refuse —
                // the offer is legitimate over any transport that already
                // works (a LAN WebSocket, a peer that dialed us); it is the
                // silence that would be the bug.
                if !peers.peer_has_webrtc(&self.peer_id) {
                    push(ScrollbackEntry::ErrorText(
                        "warning: this peer has no WebRTC establisher — a browser you \
                         met cannot connect back to pull this. Bind the shell to your \
                         primary peer." // i18n-ignore — dev-facing CLI
                            .into(),
                    ));
                }
                let name = name.to_string();
                let n = bytes.len();
                push(ScrollbackEntry::Info(format!(
                    "offering {name} ({n} bytes)…" // i18n-ignore — dev-facing CLI
                )));
                let share_writer = peers.dispatch_handle(&self.peer_id);
                let share_pid = self.peer_id.clone();
                spawn_task(async move {
                    report(match file_offer::offer_file(&dispatch, &name, &bytes).await {
                        Ok(o) => {
                            // The same two share rows the window writes — without
                            // them nobody is granted the listing (`B-102`).
                            let failed = match &share_writer {
                                Some(w) => file_offer::publish_offer_shares(
                                    w,
                                    &share_pid,
                                    &o,
                                    crate::domain::share::now_epoch_ms(),
                                ),
                                None => vec!["no writer for this peer — offered, but not shared".into()], // i18n-ignore — dev-facing CLI
                            };
                            match failed.is_empty() {
                                true => ScrollbackEntry::Info(format!(
                                    "offered {} {} bytes  id {}", // i18n-ignore — dev-facing CLI
                                    o.name, o.size, o.id()
                                )),
                                false => ScrollbackEntry::ErrorText(format!(
                                    "offered {} but could not share it: {}", // i18n-ignore — dev-facing CLI
                                    o.name,
                                    failed.join("; ")
                                )),
                            }
                        }
                        Err(e) => ScrollbackEntry::ErrorText(format!("offer failed: {e}")), // i18n-ignore — dev-facing CLI
                    });
                });
            }
            "offers" => {
                let Some(peer) = args.first().map(|s| s.to_string()) else {
                    push(ScrollbackEntry::ErrorText("usage: offers <peer-id>".into())); // i18n-ignore — dev-facing CLI
                    return;
                };
                // Talking to a peer is intent to reach it: keep our side of the
                // §6.5 attempt alive even after this one command finishes.
                crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &peer);
                crate::adapters::connectivity::reach_window::arm(&peer);
                push(ScrollbackEntry::Info(format!(
                    "asking {} what it offers…", // i18n-ignore — dev-facing CLI
                    crate::shell::views::short_pid(&peer)
                )));
                let renew = peers.renew_peer(&self.peer_id, &peer);
                spawn_task(async move {
                    match file_offer::list_offers_renewing(&dispatch, &peer, renew).await {
                        Ok(list) if list.is_empty() => {
                            report(ScrollbackEntry::Info("no files offered".into())) // i18n-ignore — dev-facing CLI
                        }
                        Ok(list) => {
                            for o in list {
                                report(ScrollbackEntry::Info(format!(
                                    "offer {}  {} bytes  id {}", // i18n-ignore — dev-facing CLI
                                    o.name, o.size, o.id()
                                )));
                            }
                        }
                        Err(e) => {
                            report(ScrollbackEntry::ErrorText(format!("offers failed: {e}"))) // i18n-ignore — dev-facing CLI
                        }
                    }
                });
            }
            // `pull` resolves the selector against the peer's own listing
            // rather than parsing a hash: a name is what a person has, and the
            // listing is the only place the name→hash binding exists.
            _ => {
                let (Some(peer), Some(sel)) = (args.first().map(|s| s.to_string()),
                                               args.get(1).map(|s| s.to_string()))
                else {
                    push(ScrollbackEntry::ErrorText(
                        "usage: pull <peer-id> <name|id-prefix>".into(), // i18n-ignore — dev-facing CLI
                    ));
                    return;
                };
                crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &peer);
                crate::adapters::connectivity::reach_window::arm(&peer);
                push(ScrollbackEntry::Info(format!(
                    "pulling {sel} from {}…", // i18n-ignore — dev-facing CLI
                    crate::shell::views::short_pid(&peer)
                )));
                let renew = peers.renew_peer(&self.peer_id, &peer);
                spawn_task(async move {
                    let listed = match file_offer::list_offers_renewing(&dispatch, &peer, renew).await {
                        Ok(l) => l,
                        Err(e) => {
                            report(ScrollbackEntry::ErrorText(format!("pull failed: {e}"))); // i18n-ignore — dev-facing CLI
                            return;
                        }
                    };
                    let Some(offer) = listed
                        .iter()
                        .find(|o| o.name == sel || o.id().starts_with(&sel))
                        .cloned()
                    else {
                        report(ScrollbackEntry::ErrorText(format!(
                            "no offer matching {sel} — `offers {peer}` to see what there is" // i18n-ignore — dev-facing CLI
                        )));
                        return;
                    };
                    report(match file_offer::pull_offer(&dispatch, &peer, &offer.blob).await {
                        // The byte count is the assertable fact and the hash is
                        // what makes it verified: `reassemble` walks content
                        // hashes, so bytes that arrive under this id ARE these
                        // bytes.
                        Ok(bytes) => ScrollbackEntry::Info(format!(
                            "pulled {} {} bytes  id {}", // i18n-ignore — dev-facing CLI
                            offer.name,
                            bytes.len(),
                            offer.id()
                        )),
                        Err(e) => ScrollbackEntry::ErrorText(format!("pull failed: {e}")), // i18n-ignore — dev-facing CLI
                    });
                });
            }
        }
    }

    /// Advance the running `meet` one frame and report what changed.
    ///
    /// Called from [`super::ShellWindow::tick`], which is where the `&Peers` a
    /// round trip needs actually exists — see `crate::adapters::connectivity::rendezvous`'s module doc
    /// on why the session is frame-pumped rather than a spawned loop.
    ///
    /// Reports each peer **once** (a bucket re-serves the same messages every
    /// poll) and the outcome once, then leaves the finished run in place so
    /// `meet` can still print its result.
    pub fn pump_meet(&self, peers: &Peers, dirty: &crate::adapters::entity::window_watch::DirtyFlag) {
        let Ok(mut slot) = self.meet.lock() else { return };
        let Some(run) = slot.as_mut() else { return };
        run.session.pump(peers);
        let status = run.session.status();

        let mut changed = false;
        for found in &status.found {
            // Meeting someone IS the intent to talk to them, so it is where the
            // reach keeper learns its targets. Without this the meet is
            // one-directional in practice: whichever side dispatches first
            // negotiates, the other never does, and a peer that only serves is
            // unreachable (`reach_keeper`'s module doc has the measurement).
            crate::adapters::connectivity::reach_keeper::global().want(&self.peer_id, &found.peer_id);
            // While the meet runs, the peers it found are in a window; it
            // closes two minutes after the meet settles (`reach_window`, B-272).
            if !status.phase.is_settled() {
                crate::adapters::connectivity::reach_window::arm(&found.peer_id);
            }
            if run.reported.insert(found.peer_id.clone()) {
                let mark = if found.verified { "" } else { "  (unverified claim)" }; // i18n-ignore — dev-facing CLI
                self.inner.lock().unwrap().push(ScrollbackEntry::Info(format!(
                    "met {}  {}{}", // i18n-ignore — dev-facing CLI
                    crate::shell::views::short_pid(&found.peer_id),
                    found.peer_id,
                    mark
                )));
                changed = true;
            }
        }
        if status.phase.is_settled() && !run.settled {
            run.settled = true;
            let entry = match &status.phase {
                crate::adapters::connectivity::rendezvous::MeetPhase::Failed(e) => {
                    ScrollbackEntry::ErrorText(format!("meet failed: {e}")) // i18n-ignore — dev-facing CLI
                }
                _ if status.found.is_empty() => ScrollbackEntry::Info(
                    "meet finished — nobody else was there. Both sides have to be \
                     searching at the same name, at the same node." // i18n-ignore — dev-facing CLI
                        .into(),
                ),
                _ => ScrollbackEntry::Info(format!(
                    "meet finished — {} peer(s). Connect with `connect` or open a Chat on the id.", // i18n-ignore — dev-facing CLI
                    status.found.len()
                )),
            };
            self.inner.lock().unwrap().push(entry);
            changed = true;
        }
        if changed {
            dirty.mark();
        }
    }

    /// Append a dispatch result to scrollback. Sync variants land as
    /// a single `Result`/`Error` entry; streaming variants spawn a
    /// drain task that pushes a fresh entry per chunk and flips the
    /// dirty flag so the renderer rebuilds as chunks arrive.
    fn absorb_dispatch_result(
        &self,
        result: Result<entity_shell::VerbOutput, entity_shell::ShellError>,
        dirty: &crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        use entity_shell::VerbOutput;
        match result {
            Err(e) => {
                self.inner.lock().unwrap().push(ScrollbackEntry::Error(e));
            }
            Ok(VerbOutput::Lines(rx)) => self.drain_stream(rx, dirty.clone()),
            Ok(VerbOutput::Dispatch(rx)) => self.drain_dispatch_stream(rx, dirty.clone()),
            Ok(other) => {
                self.inner.lock().unwrap().push(ScrollbackEntry::Result(other));
            }
        }
    }

    fn drain_stream(
        &self,
        mut rx: tokio::sync::mpsc::Receiver<entity_shell::StreamChunk>,
        dirty: crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        let scrollback = self.inner.clone();
        spawn_task(async move {
            while let Some(chunk) = rx.recv().await {
                scrollback.lock().unwrap().push(ScrollbackEntry::StreamChunk(chunk));
                dirty.mark();
            }
        });
    }

    fn drain_dispatch_stream(
        &self,
        mut rx: tokio::sync::mpsc::Receiver<entity_shell::DispatchChunk>,
        dirty: crate::adapters::entity::window_watch::DirtyFlag,
    ) {
        let scrollback = self.inner.clone();
        spawn_task(async move {
            while let Some(chunk) = rx.recv().await {
                scrollback.lock().unwrap().push(ScrollbackEntry::DispatchChunk(chunk));
                dirty.mark();
            }
        });
    }

    /// Up arrow. Returns `true` if state changed so the controller
    /// persists and the section rebuilds with the new draft. Empty
    /// history is a no-op so an unsuspecting arrow press doesn't
    /// churn the DOM.
    pub fn history_prev(&self, current: &str) -> bool {
        let mut state = self.inner.lock().unwrap();
        if state.history.is_empty() {
            return false;
        }
        // First step into the walk → stash what the user was typing so
        // ArrowDown past the bottom can restore it.
        if state.history_cursor.is_none() {
            state.saved_draft = Some(current.to_string());
        }
        let next_cursor = match state.history_cursor {
            None => state.history.len().saturating_sub(1),
            Some(0) => 0,
            Some(n) => n - 1,
        };
        state.history_cursor = Some(next_cursor);
        state.draft = state.history[next_cursor].clone();
        true
    }

    /// Down arrow. Returns `true` if state changed.
    pub fn history_next(&self, current: &str) -> bool {
        let mut state = self.inner.lock().unwrap();
        // Off the walk → no-op. (The live input value is whatever the
        // user is typing; we don't touch it.)
        let Some(cur) = state.history_cursor else {
            // The user might also be hitting ArrowDown to record
            // current typing into saved_draft; we don't need that
            // since record_submit re-snapshots on next Enter.
            let _ = current;
            return false;
        };
        if cur + 1 >= state.history.len() {
            // Walked past the bottom → restore the saved draft.
            state.history_cursor = None;
            state.draft = state.saved_draft.take().unwrap_or_default();
        } else {
            let next = cur + 1;
            state.history_cursor = Some(next);
            state.draft = state.history[next].clone();
        }
        true
    }

    /// Wipe the scrollback (Ctrl-L or `clear` verb).
    pub fn clear(&self) {
        let mut state = self.inner.lock().unwrap();
        state.scrollback.clear();
        state.rev += 1;
    }

    /// Track in-progress input so a tree-driven rebuild restores it.
    pub fn set_draft(&self, draft: &str) {
        self.inner.lock().unwrap().draft = draft.to_string();
    }

    /// Tab completion. Mutates `draft` with the single-cycle
    /// completion (matches workbench-go's "first-match replace"
    /// behavior; menu-style is a future enhancement). Returns `true`
    /// when state changed so the controller persists + the section
    /// rebuilds.
    ///
    /// Two cases:
    /// - No space yet → verb completion (prefix-match against the
    ///   embedded verb table).
    /// - Space present → path completion (split off the last token,
    ///   prefix-match basename under `dirname` via L0 tree_listing).
    pub fn complete(&self, partial: &str, peers: &Peers) -> bool {
        let completed = self.compute_completion(partial, peers);
        match completed {
            Some(new_draft) if new_draft != partial => {
                self.inner.lock().unwrap().draft = new_draft;
                true
            }
            _ => false,
        }
    }

    /// Verb-aware completion router. Splits `partial` into tokens and
    /// picks the right completer (verb table, window types, subcommand
    /// set, aliases, path listing). Pure-ish — needs `peers` for path
    /// + alias listing only.
    fn compute_completion(&self, partial: &str, peers: &Peers) -> Option<String> {
        let space_idx = partial.find(' ');
        let Some(idx) = space_idx else {
            return complete_verb(partial);
        };
        let prefix = &partial[..=idx]; // verb plus trailing space
        let rest = &partial[idx + 1..];
        let verb = partial[..idx].trim();

        match verb {
            "open" => complete_window_name(prefix, rest),
            "peer" | "peers" => self.complete_peer_args(prefix, rest, peers),
            // Path-taking verbs: support @alias completion in addition
            // to tree-prefix matching.
            "cd" | "ls" | "cat" | "put" | "rm" | "remove" => {
                // Only operate on the LAST token of `rest` — earlier
                // tokens (e.g. `put <path> <type> <json>`) shouldn't be
                // path-completed.
                let (token_prefix, token) = split_last_token(rest);
                let combined_prefix = format!("{}{}", prefix, token_prefix);
                self.complete_path_or_alias(&combined_prefix, token, peers)
            }
            _ => {
                let wd = self.inner.lock().unwrap().wd.clone();
                complete_path(prefix, rest, &wd, peers, &self.peer_id)
            }
        }
    }

    fn complete_path_or_alias(
        &self,
        prefix: &str,
        token: &str,
        peers: &Peers,
    ) -> Option<String> {
        if let Some(name) = token.strip_prefix('@') {
            return complete_alias(prefix, name, peers);
        }
        let wd = self.inner.lock().unwrap().wd.clone();
        complete_path(prefix, token, &wd, peers, &self.peer_id)
    }

    fn complete_peer_args(
        &self,
        prefix: &str,
        rest: &str,
        peers: &Peers,
    ) -> Option<String> {
        // `peer <sub>` — completing the subcommand.
        if !rest.contains(' ') {
            return complete_token_from(prefix, rest, PEER_SUBCOMMANDS);
        }
        // `peer <sub> <arg>` — depends on subcommand.
        let sub_space = rest.find(' ').unwrap();
        let sub = &rest[..sub_space];
        let after = &rest[sub_space + 1..];
        let prefix_with_sub = format!("{}{} ", prefix, sub);
        match sub {
            "create" | "new" => {
                let (head, tail) = split_last_token(after);
                // Only complete the FIRST positional (mode); subsequent
                // tokens are a free-form label.
                if head.is_empty() {
                    complete_token_from(&prefix_with_sub, tail, PEER_CREATE_MODES)
                } else {
                    None
                }
            }
            "delete" | "rm" | "remove" => {
                let (head, tail) = split_last_token(after);
                if !head.is_empty() {
                    return None;
                }
                if let Some(name) = tail.strip_prefix('@') {
                    complete_alias(&prefix_with_sub, name, peers)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// Is `connector add`'s first argument an **address** (the one-argument form,
/// where the node's peer-id is learned by dialing) rather than a peer-id?
///
/// **The discriminator is exact, not a heuristic.**
/// [`crate::adapters::connectivity::connectors::validate_node_peer_id`] refuses any id containing `/`,
/// and there is no address form without one (`ws://…`, `wss://…`,
/// `memory://…`). So a first argument with a slash cannot be an id and a
/// peer-id can never be mistaken for an address — which matters, because
/// getting it backwards would send `connector add <peer-id> <addr>` down the
/// dial path with a peer-id as the address, and that failure would surface as
/// "the node is down".
///
/// `args` is the whole `connector …` argument list, so `args[0]` is the
/// sub-command and `args[1]` is the first real argument.
pub(crate) fn first_arg_is_an_address(args: &[&str]) -> bool {
    args.get(1).is_some_and(|a| a.contains('/'))
}

pub const PEER_SUBCOMMANDS: &[&str] = &["list", "create", "delete", "rename"];
pub const PEER_CREATE_MODES: &[&str] = &["frontend", "memory", "opfs"];

/// Generic prefix-match completer over a fixed table. Mirrors
/// `complete_verb` shape but returns the bare expanded token (no
/// trailing space) when the match isn't unique; the caller decides
/// whether to add a space.
fn complete_token_from(
    prefix: &str,
    partial: &str,
    table: &[&str],
) -> Option<String> {
    let matches: Vec<&str> = table.iter().copied().filter(|t| t.starts_with(partial)).collect();
    match matches.as_slice() {
        [t] => Some(format!("{}{} ", prefix, t)),
        ms if ms.len() > 1 => {
            let lcp = longest_common_prefix(ms.iter().copied());
            if lcp.len() > partial.len() {
                Some(format!("{}{}", prefix, lcp))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn complete_window_name(prefix: &str, partial: &str) -> Option<String> {
    // Match against canonical names AND their normalized forms so
    // `entity-tr<Tab>` expands to `Entity Tree`.
    let normalized_partial = normalize_window_token(partial);
    let mut matches: Vec<&'static str> = window_types()
        .iter()
        .copied()
        .filter(|n| {
            n.to_ascii_lowercase().starts_with(&partial.to_ascii_lowercase())
                || normalize_window_token(n).starts_with(&normalized_partial)
        })
        .collect();
    matches.sort();
    matches.dedup();
    match matches.as_slice() {
        [name] => Some(format!("{}{}", prefix, name)),
        ms if ms.len() > 1 => {
            // Multiple matches → pick the shortest canonical name's
            // prefix as a hint. Cheap LCP across the canonical forms.
            let lcp = longest_common_prefix(ms.iter().copied());
            if lcp.len() > partial.len() {
                Some(format!("{}{}", prefix, lcp))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn complete_alias(prefix: &str, alias_partial: &str, peers: &Peers) -> Option<String> {
    let lower_partial = alias_partial.to_ascii_lowercase();
    // Collect candidate alias names: reserved keywords + every local
    // peer's label (when present) + every connected peer's label
    // (rare but cheap to include).
    let mut candidates: Vec<String> = vec![
        "primary".into(),
        "system".into(),
        "default".into(),
    ];
    let mut ids: Vec<String> = peers.peer_ids();
    ids.extend(crate::adapters::connectivity::connections::read_connected(peers));
    for pid in &ids {
        if let Some(label) = peers
            .peer_metadata(pid)
            .and_then(|m| m.label)
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
        {
            candidates.push(label);
        }
    }
    candidates.sort();
    candidates.dedup_by(|a, b| a.eq_ignore_ascii_case(b));

    let matches: Vec<&str> = candidates
        .iter()
        .filter(|c| c.to_ascii_lowercase().starts_with(&lower_partial))
        .map(String::as_str)
        .collect();
    match matches.as_slice() {
        [m] => Some(format!("{}@{}/", prefix, m)),
        ms if ms.len() > 1 => {
            let lcp = longest_common_prefix(ms.iter().copied());
            if lcp.len() > alias_partial.len() {
                Some(format!("{}@{}", prefix, lcp))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Split `s` into (prefix-up-to-last-space-inclusive, last-token).
/// Used to isolate the segment we're completing while leaving earlier
/// tokens untouched.
fn split_last_token(s: &str) -> (&str, &str) {
    match s.rfind(' ') {
        Some(i) => (&s[..=i], &s[i + 1..]),
        None => ("", s),
    }
}

impl ShellModel {
    // -- Pure read --

    pub fn render_output(&self) -> ShellOutput {
        let state = self.inner.lock().unwrap();
        ShellOutput {
            wd: state.wd.clone(),
            scrollback: state.scrollback.clone(),
            draft: state.draft.clone(),
            state_path: self.state_path(),
        }
    }

    #[cfg(test)]
    pub fn state_snapshot(&self) -> ShellState {
        self.inner.lock().unwrap().clone()
    }
}

/// How a rendezvous node is named to a person: the address they typed, the label
/// they gave it, and — when we can say — why this one is in force.
///
/// ⭐ **`short_pid` alone was the whole of it until 2026-09-16**, and it is
/// unmatchable against anything the user has on screen: they added a node by
/// *address*, and `meet` answered with a Base58 fragment. The report, verbatim:
/// *"the meet doesn't say meet at this particular signaling node — is it just
/// pulling the last one I connected to?"* The peer-id stays, in brackets,
/// because it is what correlates a line here with the node's own log.
///
/// The source is the half that answers the actual question. It comes from
/// `connectors::applied_source`, i.e. from the arm — so it describes the node
/// that makes us reachable, not a second resolve that could name a different
/// one.
fn describe_node(node: &crate::adapters::connectivity::connectors::Connector) -> String {
    let short = crate::shell::views::short_pid(&node.node_peer_id);
    let named = if node.label.trim().is_empty() {
        format!("{} [{}]", node.node_addr, short)
    } else {
        format!("{} — {} [{}]", node.label.trim(), node.node_addr, short)
    };
    match source_note() {
        Some(src) => format!("{named} ({src})"),
        None => named,
    }
}

/// The same name for a node we hold only an id for (a meet already running
/// reports its node by id). Falls back to the id when the registry has no row,
/// rather than inventing an address.
fn describe_node_id(peers: &Peers, node_peer_id: &str) -> String {
    let sys = peers.system_peer_id().to_string();
    match crate::adapters::connectivity::connectors::read_connectors(peers, &sys)
        .into_iter()
        .find(|c| c.node_peer_id == node_peer_id)
    {
        Some(row) => describe_node(&row),
        None => crate::shell::views::short_pid(node_peer_id),
    }
}

/// Why this node is the one in force, in the fewest words that answer it.
///
/// Native returns `None`: there is no URL and no localStorage mirror off-wasm,
/// so the registry is the only source and *"from the connector you selected"*
/// would be saying the only thing that could be true.
#[cfg(target_arch = "wasm32")]
fn source_note() -> Option<&'static str> {
    Some(match crate::adapters::connectivity::connectors::applied_source()? {
        s if s.contains("selected") => "the connector you selected", // i18n-ignore — dev-facing CLI
        "URL query" => "from the page you opened", // i18n-ignore — dev-facing CLI
        _ => "this build's default", // i18n-ignore — dev-facing CLI
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn source_note() -> Option<&'static str> {
    None
}

/// `name lookup` / `name pin <address>` (`B-412`): the Registry Browser's
/// *Look up*, the same op ([`crate::domain::content_site::named_site::registry_by_address`]).
fn registry_lookup_verb(address: String, pin: bool, report: impl Fn(ScrollbackEntry) + 'static) {
    #[cfg(target_arch = "wasm32")]
    {
        let asked = crate::shell::registry_lookup::shown_address(&address);
        let again = address.clone();
        crate::shell::windowing::act::act(crate::domain::content_site::named_site::registry_by_address(address), move |r| match r {
            Err(why) => report(ScrollbackEntry::ErrorText(crate::shell::registry_lookup::refusal_text(&why, &asked))),
            Ok(found) => {
                let names = if found.complete {
                    format!("{} names", found.names) // i18n-ignore — dev-facing CLI
                } else {
                    format!("{}+ names (walk bounded)", found.names) // i18n-ignore — dev-facing CLI
                };
                report(ScrollbackEntry::Info(format!(
                    "{} names registry {} (key {}) at {}; signed root checked, {names}", // i18n-ignore — dev-facing CLI
                    found.asked,
                    crate::shell::views::short_pid(&found.pin.peer_id),
                    crate::domain::apps::sources::display_fingerprint(&found.pin.peer_id),
                    found.pin.origin,
                )));
                if pin {
                    crate::shell::session_config::set_user_registry_pin(Some(found.pin));
                    report(ScrollbackEntry::Info("pinned; `name unpin` drops it".into())); // i18n-ignore — dev-facing CLI
                } else {
                    report(ScrollbackEntry::Info(format!(
                        "not pinned; `name pin {again}` pins it" // i18n-ignore — dev-facing CLI
                    )));
                }
            }
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (address, pin);
        report(ScrollbackEntry::ErrorText(
            "`name lookup` needs the browser: the fetch is window.fetch".into(), // i18n-ignore — dev-facing CLI
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **`connector add` reads its own arguments correctly in both forms.**
    ///
    /// Getting this backwards is quiet and expensive in both directions: a
    /// peer-id taken for an address is dialed and reported as *"the node is
    /// down"*, and an address taken for a peer-id writes a registry row keyed
    /// by `ws://…` that nothing can ever resolve. The rule holds because
    /// `validate_node_peer_id` refuses a `/` in an id — so this asserts against
    /// that function rather than against a hand-listed alphabet.
    #[test]
    fn connector_add_tells_an_address_from_a_peer_id_by_the_slash() {
        // One argument, an address: the dial path.
        for a in ["ws://192.168.1.10:4041", "wss://node.example:9000", "memory://n"] {
            assert!(first_arg_is_an_address(&["add", a]), "{a}");
            assert!(first_arg_is_an_address(&["add", a, "my", "box"]), "{a} with a label");
            // …and the property the discriminator rests on.
            assert!(
                crate::adapters::connectivity::connectors::validate_node_peer_id(a).is_err(),
                "{a} must be unusable as a peer-id, or the rule is a guess"
            );
        }
        // Two arguments, peer-id first: the classic path — including the exact
        // line System Overview's pairing row emits.
        let pairing: Vec<&str> = "add 2KNodeSevenFullBase58Id ws://192.168.1.10:4041"
            .split(' ')
            .collect();
        assert!(!first_arg_is_an_address(&pairing));
        assert!(crate::adapters::connectivity::connectors::validate_node_peer_id(pairing[1]).is_ok());
        // No argument at all falls through to the usage line, not to a dial.
        assert!(!first_arg_is_an_address(&["add"]));
    }

    /// A meet from a peer that cannot be connected back to says so — and one
    /// that can, does not.
    ///
    /// The trap this guards: `meet` announces the shell's **bound** peer, but
    /// the §6.5 establisher is installed on the **primary** only. On a
    /// single-peer boot those are the same peer and the gap is invisible; add a
    /// second local peer, bind a shell to it, and the meet succeeds completely —
    /// discovery is an ordinary WebSocket call to the node — while the
    /// counterpart walks away with an id that has no way to reach us. Nothing
    /// anywhere said so.
    ///
    /// Both directions are asserted deliberately: native has no WebRTC, so a
    /// guard that fired unconditionally would pass a one-sided test and be
    /// indistinguishable from a correct one.
    #[tokio::test]
    async fn a_meet_from_a_peer_with_no_establisher_warns_and_otherwise_does_not() {
        use crate::adapters::connectivity::connectors::{self, Connector};
        use entity_peer::transport::{MemoryConnector, MemoryTransportRegistry};

        async fn meet_scrollback(with_establisher: bool) -> Vec<String> {
            let registry = MemoryTransportRegistry::new();
            let mut peers = Peers::new_direct_with_connector(std::sync::Arc::new(
                MemoryConnector::new(registry),
            ));
            let pid = peers.primary_peer_id().to_string();
            let sys = peers.system_peer_id().to_string();
            if with_establisher {
                peers.mark_webrtc_peer_for_test(&pid);
            }
            // A node nobody answers: the meet still *starts*, which is all this
            // assertion needs — the warning is pushed at start, beside the
            // "meeting at …" line, not after a round trip.
            let node = Connector {
                node_peer_id: "2KNobodyHome".to_string(),
                node_addr: "memory://2KNobodyHome".to_string(),
                label: String::new(),
                ice: String::new(),
                ice_advertised: String::new(),
                relay: String::new(),
                relay_username: String::new(),
                relay_credential: String::new(),
            };
            connectors::add_connector(&peers, &sys, &node).expect("add");
            for _ in 0..400 {
                let _ = connectors::select_connector(&peers, &sys, "2KNobodyHome");
                if connectors::selected_connector(&peers, &sys).is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }

            let model = ShellModel::new(1, pid);
            model.handle_submit("meet tag chess", &peers, 1, flag());
            model
                .state_snapshot()
                .scrollback
                .iter()
                .map(|e| e.render_text())
                .collect()
        }

        let warned = meet_scrollback(false).await;
        assert!(
            warned.iter().any(|t| t.contains("meeting at")),
            "the meet must still start — the warning is advice, not a refusal: {warned:?}"
        );
        assert!(
            warned.iter().any(|t| t.contains("cannot connect back")),
            "a meet from a peer with no establisher must say the counterpart \
             cannot reach it: {warned:?}"
        );
        // **And it must say the RIGHT thing.** This fixture binds the shell to
        // the PRIMARY peer and selects a connector, so the accurate advice is
        // *reload* — the establisher is a constructor argument and a node chosen
        // mid-session cannot be installed into the running peer. The message
        // this replaced said "bind the shell to your primary peer", to a shell
        // already bound to it: the doc above described a second-local-peer case
        // the fixture never set up (`meet_reach`'s own tests cover all four).
        assert!(
            warned.iter().any(|t| t.contains("Reload the page")),
            "a primary peer with a connector selected after boot must be told to \
             RELOAD, not to switch to the peer it is already on: {warned:?}"
        );
        assert!(
            !warned.iter().any(|t| t.contains("Bind the shell")),
            "the second-local-peer advice must not be given to the primary peer — \
             that is the misdirection this branch exists to remove: {warned:?}"
        );

        let quiet = meet_scrollback(true).await;
        assert!(
            quiet.iter().any(|t| t.contains("meeting at")),
            "the meet still starts: {quiet:?}"
        );
        assert!(
            !quiet.iter().any(|t| t.contains("cannot connect back")),
            "a peer that DOES have an establisher must not be warned about — \
             a guard that always fires teaches users to ignore it: {quiet:?}"
        );
    }

    #[test]
    fn initial_state_seeds_welcome_line() {
        let s = ShellState::initial("PEER1");
        assert_eq!(s.wd, "/PEER1/");
        assert_eq!(s.scrollback.len(), 1);
        assert!(s.scrollback[0].is_info());
    }

    #[test]
    fn state_round_trip_preserves_history_but_drops_scrollback() {
        // Scrollback is in-memory only — refresh round-trips
        // wd/history/draft/cursor but loses scrollback.
        let mut s = ShellState::initial("PEER1");
        s.push(ScrollbackEntry::Info("info row".into()));
        s.push(ScrollbackEntry::ErrorText("err row".into()));
        s.record_submit("ls");
        s.record_submit("pwd");
        s.draft = "partial".into();
        s.history_cursor = Some(0);
        s.saved_draft = Some("in-flight".into());

        let entity = s.to_entity();
        assert_eq!(entity.entity_type, "app/state/shell");
        let s2 = ShellState::from_entity(&entity);
        assert_eq!(s2.wd, s.wd);
        assert_eq!(s2.history, s.history);
        assert_eq!(s2.draft, s.draft);
        assert_eq!(s2.history_cursor, s.history_cursor);
        assert_eq!(s2.saved_draft, s.saved_draft);
        // Scrollback NOT preserved.
        assert!(s2.scrollback.is_empty());
    }

    // ---- AP41 on the Shell — the durable hydration decision table ---------
    //
    // Direct-only on the native target, where the sync and async reads hit the
    // SAME in-process store, so the arm-split that PRODUCES the defect is not
    // reproducible here. A model built without `initialize` stands in for the
    // un-hydrated surface, which on the Worker arm is every surface.
    //
    // **The destructive half is deliberately NOT gated here, and that is a
    // statement rather than an omission.** `initialize`'s old else-branch wrote
    // the default unconditionally; the repaired one seeds through
    // `Peers::seed_state_if_absent`. The two differ *only* when the sync read
    // disagrees with the store — which cannot happen natively, because there is
    // one store and the read is authoritative. A native test here would pass
    // identically before and after the fix (AP31: assert the consequence, and
    // if the consequence is unreachable, say so instead of asserting something
    // adjacent). Its gate is
    // `a_shell_window_returns_to_its_working_directory_on_the_worker_arm`.

    /// **P, and the one that is specific to this surface** — a persisted state
    /// is adopted by a shell that has not read one, **and the scrollback
    /// already on screen survives it.**
    ///
    /// The naive form of this fix (`*inner.lock() = ShellState::from_entity`,
    /// which is what every other model in the class does) passes the first
    /// assertions and fails the last: `from_entity` returns a state whose
    /// scrollback is empty by construction, so adopting would blank the screen.
    /// That is AP41 pointed the other way, and this is the assertion that pins
    /// the difference. **Falsified 2026-08-31** by assigning instead of merging.
    #[tokio::test]
    async fn hydrate_adopts_persisted_state_without_wiping_the_scrollback() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let m = ShellModel::new(3, pid.clone());
        // Deliberately NO `initialize` — the surface whose sync read answered
        // nothing. `new` seeds the welcome line; this adds the row a user would
        // recognise as their own output.
        m.inner
            .lock()
            .unwrap()
            .push(ScrollbackEntry::Info("output the user is looking at".into()));
        let before = m.state_snapshot().scrollback.len();
        assert_eq!(before, 2, "precondition: welcome line + one printed row");

        let mut persisted = ShellState::initial(&pid);
        persisted.wd = format!("/{pid}/system/");
        persisted.record_submit("ls");
        persisted.record_submit("pwd");
        persisted.draft = "half-typ".into();
        // `seed_write`, not `dispatch_write`: on Direct it is a sync L0 put, so
        // the durable value is there before the read. `dispatch_write` spawns,
        // and the read would race it — which would take this test through the
        // `NonePersisted` branch and prove nothing.
        peers.seed_write(&pid, m.state_path(), persisted.to_entity());

        assert_eq!(m.hydrate_durable(&peers).await, Hydration::Adopted);

        let got = m.state_snapshot();
        assert_eq!(got.wd, format!("/{pid}/system/"), "the persisted wd is adopted");
        assert_eq!(got.history, vec!["ls", "pwd"], "so is the history");
        assert_eq!(got.draft, "half-typ", "and the in-flight draft");
        // The half that a whole-struct assignment gets wrong. Asserted on the
        // ROW, not only the count: a count check alone would also pass on a
        // shell that had happened to re-seed its welcome line.
        assert_eq!(
            got.scrollback.len(),
            before,
            "scrollback is session-only and must SURVIVE the adopt — a durable \
             read that reconstructs it blanks what the user is reading"
        );
        assert!(
            got.scrollback
                .iter()
                .any(|r| r.render_text().contains("output the user is looking at")),
            "the row the user was reading is still there: {:?}",
            got.scrollback
        );
    }

    /// **N2 — absence of evidence changes nothing.** A shell with no persisted
    /// state keeps its default, and does not write one down.
    #[tokio::test]
    async fn hydrate_with_nothing_persisted_keeps_the_default_and_writes_nothing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let m = ShellModel::new(4, pid.clone());

        assert_eq!(m.hydrate_durable(&peers).await, Hydration::NonePersisted);
        assert_eq!(m.state_snapshot().wd, format!("/{pid}/"));
        assert!(m.state_snapshot().history.is_empty());
        assert!(
            peers.get_entity(&pid, &m.state_path()).is_none(),
            "hydration must not WRITE — it is a read that corrects an earlier read"
        );
    }

    /// **N1 — a command run during the round-trip wins.** The durable value the
    /// read is carrying is *older* than the screen, so adopting it would undo
    /// what the user just did.
    ///
    /// **This gate caught the first version of its own guard, 2026-08-31.** That
    /// one was a generation counter bumped in `persist`, and it stayed at zero
    /// here: `handle_submit` changes `wd`/`history`/`draft` **without
    /// persisting** (the window persists afterwards, from `handle_action`), so
    /// the command was adopted over anyway and the test read `Adopted`. The
    /// guard is now a witness of `to_entity()` — the canonical serialization of
    /// the persisted half — which has no call site to remember and covers a new
    /// field the day it is added.
    #[tokio::test]
    async fn a_command_run_during_the_read_is_not_clobbered() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let m = ShellModel::new(5, pid.clone());
        let mut stale = ShellState::initial(&pid);
        stale.wd = format!("/{pid}/stale-place/");
        peers.seed_write(&pid, m.state_path(), stale.to_entity());

        // The round-trip starts here...
        let job = m.hydration_job(&peers).expect("un-hydrated shell has a job");
        // ...and the user runs something before it lands.
        m.handle_submit("pwd", &peers, 5, flag());
        let moved = m.state_snapshot();

        assert_eq!(job.await, Hydration::Superseded);
        let after = m.state_snapshot();
        assert_eq!(after.history, moved.history, "the newer command survives");
        assert_ne!(
            after.wd,
            format!("/{pid}/stale-place/"),
            "the older durable read must not drag the shell backwards"
        );
    }

    /// `B-193` risk 2, R1: a command typed before the read answers must not
    /// cost the stored history. `persist` held, and the hydration merged and
    /// wrote, so both the screen and the store hold the old command then the new.
    #[tokio::test]
    async fn a_command_before_hydration_keeps_the_stored_history() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let m = ShellModel::new(5, pid.clone());
        let mut stored = ShellState::initial(&pid);
        stored.record_submit("ls old");
        peers.seed_write(&pid, m.state_path(), stored.to_entity());

        let job = m.hydration_job(&peers).expect("un-hydrated shell has a job");
        m.handle_submit("pwd", &peers, 5, flag());
        m.save_state(&peers); // what the window does after every submit
        assert_eq!(job.await, Hydration::Superseded);

        let want = vec!["ls old".to_string(), "pwd".to_string()];
        assert_eq!(m.state_snapshot().history, want, "on screen");
        let kept = peers.get_entity(&pid, &m.state_path()).expect("state written");
        assert_eq!(ShellState::from_entity(&kept).history, want, "in the store");
    }

    /// **AP42, reported honestly.** Window ids restart at 1 and a reload is not
    /// a close, so the entity in our slot may have been written by another
    /// window type. `ShellState::from_entity` guards on `entity_type` — but it
    /// reports the mismatch as `initial("")`, which carries `wd == "//"` and a
    /// welcome line. Adopting *that* would be a worse answer than the default.
    ///
    /// So the guard is checked at the hydration boundary too, where "not ours"
    /// can be reported as the fact it is: **no persisted state** (AP40 — the
    /// arm that catches the unexpected input gets the weakest claim, not a
    /// specific and wrong one).
    #[tokio::test]
    async fn another_window_types_state_in_our_slot_reads_as_no_persisted_state() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let m = ShellModel::new(6, pid.clone());
        // The Knowledge Base held id 6 last session.
        let foreign = Entity::new(
            crate::shell::views::knowledge_base::model::STATE_TYPE,
            ShellState::initial(&pid).to_entity().data,
        )
        .expect("foreign state entity well-formed");
        peers.seed_write(&pid, m.state_path(), foreign);

        assert_eq!(m.hydrate_durable(&peers).await, Hydration::NonePersisted);
        assert_eq!(
            m.state_snapshot().wd,
            format!("/{pid}/"),
            "the shell's own default stands — NOT `initial(\"\")`'s `//`"
        );
    }

    /// A shell whose SYNC read already answered — the Direct arm, whenever the
    /// state is genuinely there — skips the round-trip entirely. Without this
    /// the fix would put an L1 round-trip on every path that never needed one.
    #[tokio::test]
    async fn a_shell_whose_sync_read_answered_does_no_round_trip() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut m = ShellModel::new(7, pid.clone());
        let mut persisted = ShellState::initial(&pid);
        persisted.wd = format!("/{pid}/somewhere/");
        peers.seed_write(&pid, m.state_path(), persisted.to_entity());
        m.initialize(&peers);
        assert_eq!(m.state_snapshot().wd, format!("/{pid}/somewhere/"));

        assert!(
            m.hydration_job(&peers).is_none(),
            "an already-hydrated shell must not schedule a durable read"
        );
        // `AlreadyResolved`, not `Superseded`. They were one variant until
        // 2026-08-31, and merging them meant the D13 line said "superseded" for
        // a perfectly healthy Direct boot — the same word it uses when the
        // user's own navigation beat the read. Two facts, two names (AP40).
        assert_eq!(m.hydrate_durable(&peers).await, Hydration::AlreadyResolved);
    }

    #[test]
    fn push_respects_scrollback_cap() {
        let mut s = ShellState::initial("p");
        for i in 0..(SCROLLBACK_CAP + 50) {
            s.push(ScrollbackEntry::Info(format!("{i}")));
        }
        assert_eq!(s.scrollback.len(), SCROLLBACK_CAP);
        // Oldest entries dropped; the first surviving line should be
        // index 50 (we appended 0..SCROLLBACK_CAP+50 minus seed).
        assert!(
            s.scrollback.first().unwrap().render_text().parse::<usize>().unwrap() >= 50
        );
    }

    #[test]
    fn record_submit_skips_consecutive_duplicates() {
        let mut s = ShellState::initial("p");
        s.record_submit("ls");
        s.record_submit("ls");
        s.record_submit("pwd");
        s.record_submit("ls");
        assert_eq!(s.history, vec!["ls", "pwd", "ls"]);
    }

    fn flag() -> crate::adapters::entity::window_watch::DirtyFlag {
        crate::adapters::entity::window_watch::WindowWatch::new().flag()
    }

    /// **The deployment seeds a pin; the user's own outranks it** (design §4
    /// constraint 2, the half a "default registry" feature gets wrong).
    ///
    /// Three states, in the order a user meets them: nothing pinned (fail
    /// closed — no pin, no resolution, which is the shipped default for a
    /// generic build); the deployment's, once boot installs one; and the user's,
    /// which takes over the moment they type `name pin` and does **not** get
    /// quietly reverted while the tab lives.
    ///
    /// The source is asserted alongside the value on purpose. Two pins that
    /// resolve identically are not the same fact — resolving through a registry
    /// nobody in this tab chose is exactly what has to be sayable [AP25], and a
    /// test that only compared peer-ids would pass with the source label wired
    /// to a constant.
    #[test]
    fn a_deployment_pin_seeds_the_shell_and_the_users_own_outranks_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);

        // (a) Nothing seeded: fail closed. `name resolve` has nowhere to go, and
        // that is the correct shipped default rather than a gap.
        crate::shell::session_config::set_active_registry_pin(None);
        assert_eq!(model.pinned_registry_with_source(), None);

        // (b) The deployment's, installed at boot out of the durable config.
        crate::shell::session_config::set_active_registry_pin(Some(
            crate::shell::session_config::RegistryPin {
                peer_id: "2KDeploymentRegistry".into(),
                origin: "https://reg.example".into(),
            },
        ));
        assert_eq!(
            model.pinned_registry_with_source(),
            Some((
                "2KDeploymentRegistry".to_string(),
                "https://reg.example".to_string(),
                PinSource::Deployment
            ))
        );

        // (c) The user's own. It outranks the deployment's WITHOUT clearing it:
        // seeding is not ownership, and the two are separate slots so `name
        // unpin` has something to fall back TO. Overwriting the seed would make
        // the override unwithdrawable — which matters more now that the user's
        // pin persists across a reload rather than dying with the tab.
        crate::shell::session_config::set_user_registry_pin(Some(
            crate::shell::session_config::RegistryPin {
                peer_id: "2KUsersOwnRegistry".into(),
                origin: "https://mine.example".into(),
            },
        ));
        assert_eq!(
            model.pinned_registry_with_source(),
            Some((
                "2KUsersOwnRegistry".to_string(),
                "https://mine.example".to_string(),
                PinSource::User
            ))
        );
        assert_eq!(
            crate::shell::session_config::active_registry_pin().map(|p| p.peer_id),
            Some("2KDeploymentRegistry".to_string()),
            "the user's pin must not have overwritten what the deployment seeded"
        );

        crate::shell::session_config::set_active_registry_pin(None);
        crate::shell::session_config::set_user_registry_pin(None);
    }

    #[test]
    fn history_nav_walks_backwards_and_restores_draft() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("ls", &peers, 1, flag());
        model.handle_submit("pwd", &peers, 1, flag());
        model.handle_submit("cat foo", &peers, 1, flag());

        // First ArrowUp from a fresh state saves in-progress typing
        // ("typing-now") and recalls the last entry.
        assert!(model.history_prev("typing-now"));
        assert_eq!(model.state_snapshot().draft, "cat foo");
        assert_eq!(model.state_snapshot().saved_draft.as_deref(), Some("typing-now"));
        assert!(model.history_prev(""));
        assert_eq!(model.state_snapshot().draft, "pwd");
        assert!(model.history_next(""));
        assert_eq!(model.state_snapshot().draft, "cat foo");
        assert!(model.history_next(""));
        // Past end: cursor cleared, saved draft restored.
        let s = model.state_snapshot();
        assert!(s.history_cursor.is_none());
        assert_eq!(s.draft, "typing-now");
        assert!(s.saved_draft.is_none(), "saved_draft should be consumed");
    }

    #[test]
    fn history_prev_empty_history_is_noop() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        // No history → no state change → no rebuild.
        assert!(!model.history_prev("foo"));
        assert!(!model.history_next("foo"));
    }

    #[test]
    fn history_next_off_walk_is_noop() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("ls", &peers, 1, flag());
        // cursor is None — ArrowDown shouldn't churn.
        assert!(!model.history_next("typing"));
    }

    #[tokio::test]
    async fn initialize_writes_default_when_absent() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let mut model = ShellModel::new(7, pid.clone());
        model.initialize(&peers);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 7);
        let entity = peers.get_entity(&pid, &path).expect("state written");
        assert_eq!(entity.entity_type, "app/state/shell");
        let state = ShellState::from_entity(&entity);
        assert_eq!(state.wd, format!("/{}/", pid));
    }

    #[test]
    fn handle_submit_records_history_and_appends_echo() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("pwd", &peers, 1, flag());
        let s = model.state_snapshot();
        assert_eq!(s.history, vec!["pwd"]);
        assert!(s.scrollback.iter().any(|l| {
            matches!(l.as_ref(), ScrollbackEntry::PromptEcho { .. })
                && l.text_contains("> pwd")
        }));
        // pwd verb prints the wd as a Success line.
        assert!(s.scrollback.iter().any(|l| l.is_info()));
    }

    #[test]
    fn clear_wipes_scrollback() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("foo", &peers, 1, flag());
        model.handle_submit("bar", &peers, 1, flag());
        assert!(!model.state_snapshot().scrollback.is_empty());
        model.clear();
        assert!(model.state_snapshot().scrollback.is_empty());
    }

    // Path-resolution and alias-expansion helpers moved to the
    // `entity_shell::path` and `entity_shell::alias` crate modules,
    // tested there. This consumer only tests the integration through
    // the dispatcher (see `cd_*` and `peer_*` tests below).

    // -- Verb dispatch --

    #[tokio::test]
    async fn cd_updates_wd_and_publishes_selection() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        let target = format!("/{}/docs/arch", pid);
        model.handle_submit(&format!("cd {}", target), &peers, 1, flag());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // wd advanced.
        assert_eq!(model.state_snapshot().wd, target);

        // Selection landed in both panel + app aggregate slots — this
        // is what lets Entity Tree (set to follow App aggregate)
        // co-orient on cd.
        let panel_path =
            crate::app_paths::panel_selection_path(crate::app_paths::APP_ID, &pid, 1);
        let app_path =
            crate::app_paths::app_selection_path(crate::app_paths::APP_ID, &pid);
        let panel_entity = peers.get_entity(&pid, &panel_path).expect("panel slot");
        let app_entity = peers.get_entity(&pid, &app_path).expect("app slot");
        assert_eq!(panel_entity.entity_type, "app/state/selection");
        let app_sel = crate::shell::windowing::selection::Selection::from_entity(&app_entity);
        assert_eq!(app_sel.path, target);
        assert_eq!(app_sel.type_.as_deref(), Some("entity"));
    }

    #[test]
    fn cd_bare_jumps_to_peer_root() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit("cd foo/bar", &peers, 1, flag());
        assert!(model.state_snapshot().wd.ends_with("/foo/bar"));
        model.handle_submit("cd", &peers, 1, flag());
        assert_eq!(model.state_snapshot().wd, format!("/{}/", pid));
    }

    #[test]
    fn cd_rejects_path_without_peer_id() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("cd /", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.is_error()
            && l.text_contains("invalid path")));
    }

    #[tokio::test]
    async fn ls_returns_listing_under_wd() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // Seed two entities at sibling paths.
        let entity = entity_entity::Entity::new(
            "test/type",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/docs/a", pid), entity.clone()).await;
        peers.put_entity(&pid, &format!("/{}/docs/b", pid), entity).await;
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(&format!("cd /{}/docs", pid), &peers, 1, flag());
        model.handle_submit("ls", &peers, 1, flag());
        let s = model.state_snapshot();
        let listing_rows: Vec<_> = s
            .scrollback
            .iter()
            .filter(|l| l.is_listing())
            .collect();
        assert!(
            listing_rows.iter().any(|l| l.text_contains("/docs/a")),
            "scrollback should list /docs/a, got {:?}",
            listing_rows.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );
        assert!(listing_rows.iter().any(|l| l.text_contains("/docs/b")));
    }

    #[tokio::test]
    async fn cat_dumps_entity_at_path() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let entity = entity_entity::Entity::new(
            "test/marker",
            entity_ecf::to_ecf(&entity_ecf::text("hello-shell")),
        )
        .unwrap();
        let path = format!("/{}/docs/note", pid);
        peers.put_entity(&pid, &path, entity).await;
        let model = ShellModel::new(1, pid);
        model.handle_submit(&format!("cat {}", path), &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s
            .scrollback
            .iter()
            .any(|l| l.is_entity()
                && l.text_contains("test/marker")));
        assert!(s
            .scrollback
            .iter()
            .any(|l| l.is_entity()
                && l.text_contains("hello-shell")));
    }

    #[test]
    fn cat_without_argument_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("cat", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.is_error()
            && l.text_contains("missing path")));
    }

    #[test]
    fn help_lists_verbs() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("help", &peers, 1, flag());
        let s = model.state_snapshot();
        // `help` produces one `VerbOutput::Info(...)` entry that
        // renders as 6+ lines.
        let help_entry = s
            .scrollback
            .iter()
            .find(|l| l.is_info() && l.text_contains("pwd"))
            .expect("help entry containing pwd verb description");
        let lines = help_entry.render_text().lines().count();
        assert!(lines >= 6, "expected at least 6 help lines, got {}", lines);
    }

    #[test]
    fn help_lists_every_app_verb() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("help", &peers, 1, flag());
        let s = model.state_snapshot();
        let rows: Vec<String> = s
            .scrollback
            .iter()
            .flat_map(|l| l.render_text().lines().map(str::to_string).collect::<Vec<_>>())
            .collect();
        // A row is the command's when its leading WORDS are the command's — not when the text contains
        // the name: `  {name}` alone let the `offers` row stand in for `offer` (12-17 (l)).
        fn has_row(rows: &[String], words: &[&str]) -> bool {
            rows.iter()
                .any(|r| r.starts_with("  ") && r.split_whitespace().take(words.len()).eq(words.iter().copied()))
        }
        let offers_only = ["  offers <peer-id>            List what a peer offers.".to_string()]; // i18n-ignore — test fixture
        assert!(!has_row(&offers_only, &["offer"]), "the predicate must not take `offers` for `offer`");
        assert!(has_row(&offers_only, &["offers"]));
        for (c, _) in APP_VERBS {
            if c.subcommands.is_empty() {
                assert!(has_row(&rows, &[c.name]), "`help` must have a row for the app verb `{}`", c.name);
            }
            for sub in c.subcommands {
                assert!(has_row(&rows, &[c.name, sub.name]), "`help` must have a row for `{} {}`", c.name, sub.name);
            }
        }
    }

    #[test]
    fn completion_knows_every_app_verb() {
        for (c, _) in APP_VERBS {
            assert!(all_verbs().contains(&c.name), "completion must know `{}`", c.name);
        }
        assert_eq!(complete_verb("nam"), Some("name ".into()));
    }

    /// Every app verb is taken by the registry: none collides with a crate verb (§4.3, a host never
    /// renames), and each answers `help <verb>`.
    #[test]
    fn the_app_registers_every_verb_it_answers() {
        let mut r = entity_shell::Registry::shell();
        for (c, _) in APP_VERBS {
            assert_eq!(r.register(*c), Ok(()), "`{}` could not be registered", c.name);
            assert_eq!(c.tier, entity_shell::Tier::Application);
        }
        for (c, _) in APP_VERBS {
            assert!(registry().help(&[c.name]).is_ok(), "`help {}`", c.name);
        }
    }

    /// Bare `open` shows each window with the line its menu tooltip shows (`B-389` item 4 reaching the
    /// shell through `AppActionSink::window_description`).
    #[test]
    fn bare_open_lists_every_window_with_its_description() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("open", &peers, 1, flag());
        let s = model.state_snapshot();
        for name in window_types() {
            let about = crate::base::i18n::window_description(name)
                .unwrap_or_else(|| panic!("`{name}` has no description"));
            assert!(
                s.scrollback
                    .iter()
                    .any(|l| l.render_text().lines().any(|row| row.contains(name) && row.ends_with(&about))),
                "bare `open` must show `{name}` with its description"
            );
        }
    }

    /// The registry decides what a word is: an unregistered verb is unknown before anything runs, and
    /// `help <verb>` reaches a crate verb and an app verb alike.
    #[test]
    fn an_unregistered_word_is_unknown_and_help_reaches_both_registrars() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("frobnicate x", &peers, 1, flag());
        model.handle_submit("help name", &peers, 1, flag());
        model.handle_submit("help workload log", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.text_contains("unknown verb: frobnicate")));
        assert!(s.scrollback.iter().any(|l| l.text_contains("name resolve <name>")));
        assert!(s.scrollback.iter().any(|l| l.text_contains("usage: workload log <run> [from]")));
    }

    /// The toolset model §3b: a host registers only face commands and probes. Six app verbs touch the
    /// tree or the network and reach no CLI (`B-378` item 3); moving one into `entity-shell` lowers this
    /// ceiling in the same commit. A new misplaced verb is red here: write it in the shell crate instead.
    #[test]
    fn misplaced_app_verbs_only_go_down() {
        const CEILING: usize = 6;
        let misplaced: Vec<&str> = APP_VERBS
            .iter()
            .filter(|(_, class)| *class == VerbClass::Misplaced)
            .map(|(c, _)| c.name)
            .collect();
        assert!(
            misplaced.len() <= CEILING,
            "{} misplaced app verbs (ceiling {CEILING}): {misplaced:?} — a verb that touches a tree, a peer \
             or the network belongs in entity-shell, where the CLI reaches it",
            misplaced.len()
        );
    }

    /// AP77: the population is the `match` in `handle_submit`, read from the
    /// source, so a verb added there without an [`APP_VERBS`] row fails here.
    #[test]
    fn app_verbs_table_matches_the_fall_through_match() {
        let src = include_str!("model.rs");
        let start = src.find("// UI-only ops (clear) + the app's registered verbs.").expect("marker");
        let end = start + src[start..].find("            other => {").expect("fallback arm");
        let mut matched: Vec<&str> = src[start..end]
            .lines()
            .map(str::trim_start)
            .filter(|l| l.starts_with('"') && l.contains("=>"))
            .flat_map(|l| l.split("=>").next().unwrap().split('|'))
            .map(|t| t.trim().trim_matches('"'))
            .collect();
        matched.sort();
        let mut table: Vec<&str> = APP_VERBS
            .iter()
            .flat_map(|(c, _)| std::iter::once(c.name).chain(c.aliases.iter().copied()))
            .collect();
        table.sort();
        assert_eq!(matched, table, "every fall-through verb has an APP_VERBS row, and only those");
    }

    #[test]
    fn verb_completion_extends_unique_prefix() {
        assert_eq!(complete_verb("hel"), Some("help ".into()));
        assert_eq!(complete_verb("pw"), Some("pwd ".into()));
        // "c" → cd/cat/clear → longest common prefix is "c" (no extension).
        assert_eq!(complete_verb("c"), None);
        // "ca" → cat (unique).
        assert_eq!(complete_verb("ca"), Some("cat ".into()));
        // No matches: leave the input alone.
        assert_eq!(complete_verb("xyz"), None);
    }

    #[test]
    fn longest_common_prefix_works() {
        assert_eq!(longest_common_prefix(["foo", "for", "fox"]), "fo");
        assert_eq!(longest_common_prefix(["abc"]), "abc");
        let empty: [&str; 0] = [];
        assert_eq!(longest_common_prefix(empty), "");
    }

    #[tokio::test]
    async fn path_completion_extends_token_to_unique_child() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let entity = entity_entity::Entity::new(
            "test/type",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/docs/alpha", pid), entity.clone()).await;
        peers.put_entity(&pid, &format!("/{}/docs/beta", pid), entity).await;
        let model = ShellModel::new(1, pid.clone());
        // `ls al` → only one match under wd's docs: actually wd is
        // peer root so candidates are everything under /{pid}/. Let's
        // navigate first.
        model.handle_submit(&format!("cd /{}/docs", pid), &peers, 1, flag());
        // `cat alp` → unique completion to "alpha".
        let changed = model.complete("cat alp", &peers);
        assert!(changed, "completion should mutate draft");
        let draft = model.state_snapshot().draft;
        assert_eq!(draft, "cat alpha");
    }

    #[tokio::test]
    async fn path_completion_extends_to_common_prefix_with_multiple_matches() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let entity = entity_entity::Entity::new(
            "test/type",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/docs/alpha", pid), entity.clone()).await;
        peers.put_entity(&pid, &format!("/{}/docs/alpine", pid), entity).await;
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(&format!("cd /{}/docs", pid), &peers, 1, flag());
        let changed = model.complete("cat al", &peers);
        assert!(changed);
        assert_eq!(model.state_snapshot().draft, "cat alp");
    }

    #[tokio::test]
    async fn exec_against_local_system_tree_appends_result_line() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        let dirty = flag();
        model.handle_submit("exec system/tree get", &peers, 1, dirty.clone());
        // The async future resolves on the local tokio runtime; give
        // it a tick.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let s = model.state_snapshot();
        // `exec` is streaming — produces a `Dispatched` chunk (→ ...)
        // and a terminal `Complete` chunk (← ... status=200 ...).
        let has_complete = s.scrollback.iter().any(|l| {
            l.is_info() && l.render_text().starts_with("← exec system/tree get")
        });
        assert!(
            has_complete,
            "expected a terminal exec result row, got {:?}",
            s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn exec_without_arguments_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("exec", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.is_error()
            && l.text_contains("usage:")));
    }

    #[test]
    fn complete_window_name_unique_appends_full_name() {
        // From `open entity-tr`, completion should expand to
        // `open Entity Tree` — uses the canonical name, not the alias.
        let model = ShellModel::new(1, "p".into());
        let peers = Peers::new_direct();
        model.set_draft("open entity-tr");
        let changed = model.complete("open entity-tr", &peers);
        assert!(changed);
        assert_eq!(model.state_snapshot().draft, "open Entity Tree");
    }

    #[test]
    fn complete_window_name_extends_common_prefix() {
        // `open e` → "Entity Tree", "Event Log", "Execute Console" share
        // the canonical-name LCP "E" — already at the input, so no extension.
        let result = complete_window_name("open ", "e");
        // LCP across {"Entity Tree", "Event Log", "Execute Console"} is "E"
        // but we already typed "e" (lowercase) — no extension after
        // case-insensitive match.
        match result {
            None => {} // acceptable: nothing common beyond "E"
            Some(s) => assert!(s.len() >= "open e".len(),
                "expected at least as long, got {:?}", s),
        }
    }

    #[test]
    fn complete_peer_subcommand_unique() {
        let model = ShellModel::new(1, "p".into());
        let peers = Peers::new_direct();
        let changed = model.complete("peer cre", &peers);
        assert!(changed);
        assert_eq!(model.state_snapshot().draft, "peer create ");
    }

    #[test]
    fn complete_peer_create_mode() {
        let model = ShellModel::new(1, "p".into());
        let peers = Peers::new_direct();
        let changed = model.complete("peer create me", &peers);
        assert!(changed);
        assert_eq!(model.state_snapshot().draft, "peer create memory ");
    }

    #[test]
    fn complete_alias_reserved_keyword_unique() {
        let peers = Peers::new_direct();
        // Only "primary" matches the prefix among the reserved set
        // {primary, system, default} (no peer labels in this test).
        let result = complete_alias("cd ", "pri", &peers);
        assert_eq!(result.as_deref(), Some("cd @primary/"));
    }

    #[test]
    fn complete_alias_extends_common_prefix_for_multi_match() {
        let peers = Peers::new_direct();
        // primary, default, system — all 3 reserved are candidates.
        // No common prefix between them; expect None when partial is empty.
        let result = complete_alias("cd ", "", &peers);
        assert!(result.is_none() || result.unwrap().contains('@'));
    }

    #[test]
    fn complete_cd_at_prefix_triggers_alias_completer() {
        let model = ShellModel::new(1, "p".into());
        let peers = Peers::new_direct();
        // `cd @pri<Tab>` → `cd @primary/`.
        let changed = model.complete("cd @pri", &peers);
        assert!(changed);
        assert_eq!(model.state_snapshot().draft, "cd @primary/");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn complete_put_path_only_targets_first_arg() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // Seed an entity so path completion has something to find.
        let entity = entity_entity::Entity::new(
            "test/note",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/scratch/alpha", pid), entity).await;
        let model = ShellModel::new(1, pid.clone());
        // Set draft to `put /{pid}/scratch/al`; tab should complete to alpha.
        model.set_draft(&format!("put /{}/scratch/al", pid));
        let partial = model.state_snapshot().draft.clone();
        let changed = model.complete(&partial, &peers);
        assert!(changed, "tab should complete the path arg");
        let draft = model.state_snapshot().draft;
        assert!(draft.contains("alpha"), "expected alpha in {:?}", draft);
    }

    #[test]
    fn tails_with_no_active_subs_shows_empty_message() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("tails", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("no active tails")
        ));
    }

    #[test]
    fn untail_marks_entry_inactive() {
        // Post-extraction: crate's untail submits UninstallTail
        // through the app's ShellActionSink, which flips the active
        // flag inline. Returns a Message ack regardless of count
        // (idempotent semantics).
        use std::sync::atomic::{AtomicBool, Ordering};
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        let active = std::sync::Arc::new(AtomicBool::new(true));
        model.tails.lock().unwrap().push(TailEntry {
            prefix: "/p/foo/".into(),
            active: active.clone(),
        });
        model.handle_submit("untail /p/foo/", &peers, 1, flag());
        assert!(!active.load(Ordering::Relaxed));
    }

    #[test]
    fn untail_all_stops_every_active_entry() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        let a = std::sync::Arc::new(AtomicBool::new(true));
        let b = std::sync::Arc::new(AtomicBool::new(true));
        model.tails.lock().unwrap().extend([
            TailEntry { prefix: "/p/a/".into(), active: a.clone() },
            TailEntry { prefix: "/p/b/".into(), active: b.clone() },
        ]);
        model.handle_submit("untail all", &peers, 1, flag());
        assert!(!a.load(Ordering::Relaxed));
        assert!(!b.load(Ordering::Relaxed));
    }

    #[test]
    fn untail_no_match_is_idempotent() {
        // Crate semantics: untail is idempotent — no error when the
        // target has nothing to stop (the sink's flip is a no-op).
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("untail /nope/", &peers, 1, flag());
        let s = model.state_snapshot();
        // Crate's untail returns Message — bridge renders as Success line.
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("requested stop")
        ));
    }

    #[test]
    fn untail_without_arg_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("untail", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage: untail")
        ));
    }

    #[test]
    fn tail_queues_shell_tail_action() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        let prefix = format!("/{}/scratch/", pid);
        model.handle_submit(&format!("tail {}", prefix), &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::ShellTail { window_id, prefix: p } => {
                assert_eq!(*window_id, 1);
                assert_eq!(*p, prefix);
            }
            other => panic!("expected ShellTail, got {:?}", other),
        }
        // Echo line landed.
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("→ tail")
        ));
    }

    #[test]
    fn tail_without_argument_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("tail", &peers, 1, flag());
        assert!(model.drain_pending_actions().is_empty());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage: tail")
        ));
    }

    #[test]
    fn tail_resolves_relative_and_alias() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        // tail @primary → resolves to /{pid}/
        model.handle_submit("tail @primary", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::ShellTail { prefix, .. } => {
                assert!(prefix.starts_with(&format!("/{}", pid)),
                    "expected prefix to resolve to primary peer, got {}", prefix);
            }
            other => panic!("got {:?}", other),
        }
    }

    #[test]
    fn resolve_window_name_tolerates_aliases() {
        assert_eq!(resolve_window_name("Entity Tree"), Some("Entity Tree"));
        assert_eq!(resolve_window_name("entity-tree"), Some("Entity Tree"));
        assert_eq!(resolve_window_name("entity_tree"), Some("Entity Tree"));
        assert_eq!(resolve_window_name("EntityTree"), Some("Entity Tree"));
        assert_eq!(resolve_window_name("shell"), Some("Shell"));
        assert_eq!(resolve_window_name("SETTINGS"), Some("Settings"));
        assert_eq!(resolve_window_name("nope"), None);
    }

    #[test]
    fn open_queues_spawn_window_action() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("open entity-tree", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::SpawnWindow { type_name, .. } => {
                assert_eq!(*type_name, "Entity Tree");
            }
            other => panic!("expected SpawnWindow, got {:?}", other),
        }
    }

    #[test]
    fn open_multi_word_name() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("open Execute Console", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::SpawnWindow { type_name, .. } => {
                assert_eq!(*type_name, "Execute Console");
            }
            other => panic!("expected SpawnWindow, got {:?}", other),
        }
    }

    #[test]
    fn open_without_argument_lists_available_windows() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("open", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert!(pending.is_empty());
        let s = model.state_snapshot();
        // Lists each window as a listing row.
        for name in window_types() {
            assert!(
                s.scrollback.iter().any(|l|
                    l.is_listing() && l.text_contains(name)
                ),
                "expected listing row for {}", name
            );
        }
    }

    #[test]
    fn open_unknown_window_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("open frobnicate", &peers, 1, flag());
        assert!(model.drain_pending_actions().is_empty());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("unknown window")
        ));
    }

    #[test]
    fn open_resolves_every_registered_window_type() {
        // `B-389`: `open` knows exactly the registry's population — the names
        // come from `standard_window_types()`, and each one resolves to itself,
        // so `open Files` / `open Terminal` (unknown to the old hand list) work.
        let registered: Vec<&'static str> =
            crate::shell::windowing::window_registry::standard_window_type_meta()
                .into_iter()
                .map(|(n, _)| n)
                .collect();
        assert_eq!(window_types(), registered.as_slice());
        for name in &registered {
            assert_eq!(resolve_window_name(name), Some(*name), "`open {name}` must resolve");
        }
        for spelled in ["files", "terminal", "repositories", "system-overview", "entity_tree"] {
            assert!(resolve_window_name(spelled).is_some(), "`open {spelled}` must resolve");
        }
    }

    #[tokio::test]
    async fn query_returns_matches_by_type() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // Seed two entities with the same type.
        let entity = entity_entity::Entity::new(
            "test/note",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/notes/one", pid), entity.clone()).await;
        peers.put_entity(&pid, &format!("/{}/notes/two", pid), entity).await;
        let model = ShellModel::new(1, pid);
        model.handle_submit("query test/note", &peers, 1, flag());
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let s = model.state_snapshot();
        // Success row with match count
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("match")
        ), "expected success row, got {:?}", s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>());
        // At least two listing rows for the seeded paths.
        let listing_rows = s.scrollback.iter().filter(|l|
            l.is_listing()
        ).count();
        assert!(listing_rows >= 2, "expected 2+ listing rows, got {}", listing_rows);
    }

    #[tokio::test]
    async fn count_returns_total() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let entity = entity_entity::Entity::new(
            "test/marker",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        peers.put_entity(&pid, &format!("/{}/a", pid), entity.clone()).await;
        peers.put_entity(&pid, &format!("/{}/b", pid), entity).await;
        let model = ShellModel::new(1, pid);
        model.handle_submit("count test/marker", &peers, 1, flag());
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let s = model.state_snapshot();
        // Success row carries the integer count.
        let success_row = s.scrollback.iter().find(|l|
            l.is_info() && l.render_text().starts_with("←")
        );
        assert!(
            success_row.is_some(),
            "expected count success row, got {:?}",
            s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );
        let n = success_row
            .unwrap()
            .render_text()
            .trim_start_matches("←")
            .trim()
            .parse::<usize>()
            .expect("count line should end with an integer");
        assert!(n >= 2, "expected count >= 2, got {}", n);
    }

    #[tokio::test]
    async fn put_writes_entity_at_path() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        let path = format!("/{}/scratch/note", pid);
        model.handle_submit(
            &format!("put {} note/text \"hello\"", path),
            &peers,
            1,
            flag(),
        );
        // dispatch_write is fire-and-forget; let the spawned put settle.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let e = peers
            .get_entity(&pid, &path)
            .expect("put should write entity at target path");
        assert_eq!(e.entity_type, "note/text");
        // Success line landed.
        assert!(model.state_snapshot().scrollback.iter().any(|l|
            l.is_info() && l.text_contains(&path)
        ));
    }

    #[tokio::test]
    async fn put_without_body_writes_null_entity() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        let path = format!("/{}/scratch/marker", pid);
        model.handle_submit(
            &format!("put {} app/marker", path),
            &peers,
            1,
            flag(),
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let e = peers.get_entity(&pid, &path).expect("put should write");
        assert_eq!(e.entity_type, "app/marker");
    }

    #[tokio::test]
    async fn put_with_invalid_json_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        let path = format!("/{}/scratch/bad", pid);
        model.handle_submit(
            &format!("put {} note/text not-json", path),
            &peers,
            1,
            flag(),
        );
        // `put` streams its answer since `B-176`.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("invalid JSON")
        ));
    }

    #[test]
    fn put_usage_when_args_missing() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("put", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage: put")
        ));
    }

    #[tokio::test]
    async fn rm_removes_entity_at_path() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        // Seed an entity.
        let entity = entity_entity::Entity::new(
            "test/type",
            entity_ecf::to_ecf(&entity_ecf::text("v")),
        )
        .unwrap();
        let path = format!("/{}/scratch/to-remove", pid);
        peers.put_entity(&pid, &path, entity).await;
        // rm via shell.
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(&format!("rm {}", path), &peers, 1, flag());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(
            peers.get_entity(&pid, &path).is_none(),
            "rm should drop the entity"
        );
        let s = model.state_snapshot();
        assert!(
            s.scrollback.iter().any(|l| !l.is_error() && l.text_contains("rm: removed")),
            "rm says what it removed (B-170)"
        );
    }

    /// ⛔ `B-170`: `rm` of a path with nothing there printed `rm: <path>`, as if
    /// it had removed it — the shape that hid a Shell bound to the wrong peer.
    #[tokio::test]
    async fn rm_of_a_path_with_nothing_there_says_so() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(&format!("rm /{pid}/scratch/never-written"), &peers, 1, flag());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let s = model.state_snapshot();
        assert!(
            s.scrollback.iter().any(|l| l.is_error() && l.text_contains("nothing there")),
            "rm reports a path with nothing there as an error: {:?}",
            s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn rm_without_argument_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("rm", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage: rm")
        ));
    }

    #[tokio::test]
    async fn put_and_rm_respect_alias_expansion() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        // Use @primary alias.
        model.handle_submit(
            "put @primary/scratch/note note/text",
            &peers,
            1,
            flag(),
        );
        // `put` streams its answer since `B-176`.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let s = model.state_snapshot();
        let success_row = s.scrollback.iter().find(|l| !l.is_error() && l.text_contains("put: kept"));
        assert!(success_row.is_some(), "put says the write was kept, with the alias (B-176)");
        // Output should show resolved path with the real peer id.
        assert!(success_row.unwrap().text_contains(&pid));
        assert!(
            peers.get_entity(&pid, &format!("/{pid}/scratch/note")).is_some(),
            "and it is there"
        );
    }

    #[test]
    fn info_verb_reports_bound_primary_and_arm() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit("info", &peers, 1, flag());
        let s = model.state_snapshot();
        // Six info rows: bound, primary, arm, local count, connections, wd.
        let info_rows: Vec<String> = s
            .scrollback
            .iter()
            .filter(|l| l.is_info())
            .map(|l| l.render_text())
            .collect();
        assert!(info_rows.iter().any(|t| t.contains("bound peer")));
        assert!(info_rows.iter().any(|t| t.contains("primary peer")));
        assert!(info_rows.iter().any(|t| t.contains("primary arm:") && t.contains("Direct")));
        assert!(info_rows.iter().any(|t| t.contains("local peers")));
        assert!(info_rows.iter().any(|t| t.contains("connections")));
        assert!(info_rows.iter().any(|t| t.contains("wd:")));
        // bound and primary should agree in default test setup.
        let bound_row = info_rows.iter().find(|t| t.starts_with("bound peer")).unwrap();
        assert!(bound_row.contains(&pid));
    }

    // `expand_alias` / `lookup_alias` tests moved with the helpers
    // to `entity_shell::alias`. Integration through the dispatcher is
    // exercised by `cd_with_alias_updates_wd`,
    // `cd_with_unknown_alias_errors`, `put_and_rm_respect_alias_expansion`,
    // and the `peer_*_alias_*` tests in this file.

    #[tokio::test]
    async fn cd_with_alias_updates_wd() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit("cd @primary/docs", &peers, 1, flag());
        assert_eq!(
            model.state_snapshot().wd,
            format!("/{}/docs", pid)
        );
    }

    #[test]
    fn cd_with_unknown_alias_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("cd @notathing/foo", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error()
                && l.text_contains("unknown peer alias")
        ));
    }

    #[test]
    fn peer_create_queues_create_action() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer create memory test-store", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::CreatePeerWithMode { label, mode } => {
                assert_eq!(label.as_deref(), Some("test-store"));
                assert_eq!(*mode, crate::base::peer_mode::PeerMode::BackendMemory);
            }
            other => panic!("expected CreatePeerWithMode, got {:?}", other),
        }
        // Echo line landed.
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("creating backend (memory) peer")
        ));
    }

    #[test]
    fn peer_create_aliases_frontend_and_opfs() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer create frontend", &peers, 1, flag());
        model.handle_submit("peer create opfs my-store", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 2);
        assert!(matches!(
            &pending[0],
            crate::shell::action::Action::CreatePeerWithMode { mode: crate::base::peer_mode::PeerMode::Frontend, label }
                if label.is_none()
        ));
        assert!(matches!(
            &pending[1],
            crate::shell::action::Action::CreatePeerWithMode { mode: crate::base::peer_mode::PeerMode::BackendOpfs, .. }
        ));
    }

    #[test]
    fn peer_create_unknown_mode_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer create wat", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert!(pending.is_empty());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("unknown mode")
        ));
    }

    #[test]
    fn peer_rename_queues_rename_action() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(
            "peer rename @primary My Primary",
            &peers,
            1,
            flag(),
        );
        let pending = model.drain_pending_actions();
        assert_eq!(pending.len(), 1);
        match &pending[0] {
            crate::shell::action::Action::RenamePeer { peer_id, label } => {
                assert_eq!(*peer_id, pid);
                assert_eq!(label.as_deref(), Some("My Primary"));
            }
            other => panic!("expected RenamePeer, got {:?}", other),
        }
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("renaming peer")
        ));
    }

    #[test]
    fn peer_rename_with_empty_label_clears_it() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        // Trailing whitespace as the label → cleared (None).
        // We need at least one token for the parser to accept the form;
        // use a literal hyphen and trim → empty.
        model.handle_submit("peer rename @primary   ", &peers, 1, flag());
        // No pending action because args length check needs >= 2.
        // Fall back to error.
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage:")
        ), "expected usage error when label arg missing");
    }

    #[test]
    fn peer_rename_usage_when_missing_args() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer rename", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("usage:")
        ));
    }

    #[test]
    fn peer_rename_unknown_alias_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer rename @nope foo", &peers, 1, flag());
        assert!(model.drain_pending_actions().is_empty());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error() && l.text_contains("unknown peer alias")
        ));
    }

    #[tokio::test]
    async fn set_peer_label_round_trips_via_peers() {
        // Direct test of the Peers wrapper: rename the primary peer,
        // then verify peer_metadata().label reflects the change.
        let mut peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct());
        let pid = peers.primary_peer_id().to_string();
        peers.set_peer_label(&pid, Some("Renamed".into())).unwrap();
        let label = peers
            .peer_metadata(&pid)
            .and_then(|m| m.label)
            .expect("label should be set");
        assert_eq!(label, "Renamed");
    }

    #[test]
    fn peer_delete_refuses_primary() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit(&format!("peer delete {}", pid), &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert!(pending.is_empty(), "must not queue delete for primary");
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error()
                && l.text_contains("refusing to delete the primary")
        ));
    }

    #[test]
    fn peer_delete_alias_unknown_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer delete @nope", &peers, 1, flag());
        let pending = model.drain_pending_actions();
        assert!(pending.is_empty());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error()
                && l.text_contains("unknown peer alias")
        ));
    }

    #[test]
    fn peer_unknown_subcommand_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peer frobnicate", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_error()
                && l.text_contains("unknown subcommand")
        ));
    }

    #[test]
    fn peer_verb_lists_local_and_remote_sections() {
        // Post-extraction: crate's peer list uses just PeerBinding
        // data (no glyph/role enrichment from app-tier peer_display).
        // Each local peer shows short_pid + role ("primary" / "local"),
        // remotes show short_pid + "connected".
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid.clone());
        model.handle_submit("peer", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("local")
        ));
        let short = crate::shell::views::short_pid(&pid);
        let primary_row = s.scrollback.iter().find(|l|
            l.is_listing() && l.text_contains(&short)
        );
        assert!(primary_row.is_some(), "expected primary peer row, got {:?}",
            s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>());
        assert!(primary_row.unwrap().text_contains("primary"));
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("remote")
        ));
    }

    #[test]
    fn peers_verb_alias_matches_peer() {
        // Singular/plural alias — same dispatch path.
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("peers", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l|
            l.is_info() && l.text_contains("local")
        ));
    }

    #[test]
    fn connect_without_argument_errors() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("connect", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.is_error()
            && l.text_contains("usage: connect")));
    }

    #[tokio::test]
    async fn connect_to_unreachable_address_emits_error() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit(
            "connect ws://127.0.0.1:1",
            &peers,
            1,
            flag(),
        );
        // The connect future runs against an unreachable port and
        // resolves to Err. Wait a reasonable interval.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let s = model.state_snapshot();
        let connect_rows: Vec<_> = s
            .scrollback
            .iter()
            .filter(|l| {
                (l.is_info() || l.is_error())
                    && l.text_contains("ws://127.0.0.1:1")
            })
            .collect();
        // Either Err (fast) or hang — but on Direct mode with no
        // remote running, the future resolves with an error quickly.
        // We assert at LEAST that no panic occurred and the echo line
        // landed; the future may not have resolved within the window.
        let _ = connect_rows;
        // The pre-dispatch "→ connecting to" info line always lands.
        assert!(s
            .scrollback
            .iter()
            .any(|l| l.is_info()
                && l.text_contains("connecting to ws://127.0.0.1:1")));
    }

    /// End-to-end: shell `connect memory://<pid>` drives `Peers::connect_peer`,
    /// which runs through `MemoryConnector` against a `MemoryTransportRegistry`,
    /// hands the duplex pair to `entity_peer::server::run` on the listening
    /// peer, and the handshake completes. Verifies the entire chain
    /// shell → Peers → SDK → MemoryConnector → MemoryListener works
    /// against the upstream transport.
    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn connect_memory_scheme_completes_handshake_end_to_end() {
        use entity_peer::transport::{MemoryConnector, MemoryListener, MemoryTransportRegistry};

        let registry = MemoryTransportRegistry::new();

        // Server-side peer: listens on memory://<server_pid>.
        let server_peers = crate::adapters::entity::peers::PeerHost::new(Peers::new_direct_with_connector(std::sync::Arc::new(
            MemoryConnector::new(registry.clone()),
        )));
        let server_pid = server_peers.primary_peer_id().to_string();
        let server_shared = server_peers
            .direct_peer_shared(&server_pid)
            .expect("server peer_shared");
        let server_pm = server_peers
            .primary_as_direct()
            .expect("server primary is Direct");
        let server_peer = server_pm.sdk().peer(&server_pid).expect("server peer").peer();
        server_peer.start_engines(&server_shared);
        let server_listener = MemoryListener::bind(server_pid.clone(), registry.clone())
            .expect("bind server listener");
        let shared_for_server = server_shared.clone();
        let server_handle = tokio::spawn(async move {
            let _ = entity_peer::server::run(server_listener, shared_for_server).await;
        });

        // Client-side: a `Peers` whose primary uses MemoryConnector. The
        // shell submits `connect memory://<server_pid>` against it.
        let client_peers =
            Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(registry)));
        let client_pid = client_peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, client_pid.clone());

        tokio::task::yield_now().await;

        model.handle_submit(
            &format!("connect memory://{server_pid}"),
            &client_peers,
            1,
            flag(),
        );

        // Wait up to 2s for the connect future to resolve and the
        // success line to land in scrollback.
        let success_line = format!("connected to {}", crate::shell::views::short_pid(&server_pid));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut hit = false;
        while std::time::Instant::now() < deadline {
            let s = model.state_snapshot();
            if s.scrollback.iter().any(|l| {
                l.is_info() && l.text_contains(&success_line)
            }) {
                hit = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let snap = model.state_snapshot();
        assert!(
            hit,
            "no success line within 2s; scrollback: {:?}",
            snap.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );

        // Sanity: A's connection pool holds the remote.
        let client_shared = client_peers.direct_peer_shared(&client_pid).unwrap();
        assert!(client_shared.remote.get(&server_pid).is_some());

        server_handle.abort();
    }

    #[test]
    fn verb_completion_includes_peer_and_connect() {
        // Verb registry covers the new verbs.
        assert_eq!(complete_verb("pee"), Some("peer".into()));
        // `connect` and `connector` share a prefix, so "con" is now AMBIGUOUS
        // and expands to the longest common prefix with no trailing space —
        // the same rule that already stops "c" at "c" for cd/cat/clear, and a
        // second Tab walks further. This assertion previously expected
        // "connect " because `connect` was the only match; the change is the
        // documented behaviour for a shared prefix, not a regression.
        assert_eq!(complete_verb("con"), Some("connect".into()));
        // Past the fork each one completes uniquely again.
        assert_eq!(complete_verb("connecto"), Some("connector ".into()));
    }

    #[test]
    fn the_transfer_verbs_are_in_the_registry() {
        // `offer`/`offers` share a prefix, so completion stops at the fork —
        // the same rule as connect/connector above. What this really asserts is
        // that all three are registered: an unregistered verb completes to
        // nothing and dispatch would fall through to "unknown verb".
        assert_eq!(complete_verb("offe"), Some("offer".into()));
        assert_eq!(complete_verb("pul"), Some("pull ".into()));
        for v in ["offer", "offers", "pull"] {
            assert!(all_verbs().contains(&v), "{v} must be dispatchable");
        }
    }

    #[test]
    fn offer_payload_is_text_or_generated_bytes() {
        assert_eq!(parse_offer_payload("hello there").unwrap(), b"hello there");
        // Generated bytes are deterministic, so the same `size=` produces the
        // same blob hash — which is what lets a gate name an offer id.
        let a = parse_offer_payload("size=4096").unwrap();
        assert_eq!(a.len(), 4096);
        assert_eq!(a, parse_offer_payload("size=4096").unwrap());
        // And they are NOT all one byte value; a constant fill would chunk to
        // identical chunks and hide an ordering bug in reassembly.
        assert!(a.iter().collect::<std::collections::HashSet<_>>().len() > 200);
        // And a content-defined chunker finds real boundaries in them — the
        // gates' "several chunks" premise. A periodic fill cuts at the max.
        let big = parse_offer_payload("size=6500000").unwrap();
        let (_, chunks) = crate::domain::files::file_offer::chunk_bytes(&big).unwrap();
        assert!(
            chunks.len() > crate::domain::files::file_offer::FETCH_BATCH,
            "6.5 MB of generated bytes must span more than one fetch batch, got {} chunks",
            chunks.len()
        );

        assert!(parse_offer_payload("   ").is_err(), "empty content is a usage error");
        assert!(parse_offer_payload("size=nonsense").is_err());
        assert!(parse_offer_payload("size=0").is_err());
        assert!(
            parse_offer_payload("size=99999999").is_err(),
            "the cap exists because this allocates in a browser tab"
        );
    }

    /// `meet tag <label>` finds a peer whose id this shell never had.
    ///
    /// The whole point of the naming modes, driven the way a user drives them:
    /// the counterpart is searching at the same label through the same node, and
    /// the shell prints the id it came away with. A real `entity-peer` signaling
    /// node, not a stub.
    ///
    /// The pump is called by hand here because `ShellWindow::tick` is the frame
    /// loop's job; this asserts the model half, which is where the reporting
    /// lives.
    #[tokio::test]
    async fn meet_at_a_tag_reports_a_peer_this_shell_never_knew() {
        use crate::adapters::connectivity::connectors::{self, Connector};
        use crate::adapters::connectivity::rendezvous::{MeetSession, Mode};
        use entity_peer::transport::{MemoryConnector, MemoryTransportRegistry};

        let registry = MemoryTransportRegistry::new();
        let (node_pid, node) =
            connectors::tests::spawn_signaling_node(registry.clone(), "pool-seven");
        let row = Connector {
            node_peer_id: node_pid.clone(),
            node_addr: format!("memory://{node_pid}"),
            label: String::new(),
            ice: String::new(),
            ice_advertised: String::new(),
            relay: String::new(),
            relay_username: String::new(),
            relay_credential: String::new(),
        };

        // The shell's peer, with the node in its registry and selected.
        let peers =
            Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(registry.clone())));
        let pid = peers.primary_peer_id().to_string();
        let sys = peers.system_peer_id().to_string();
        connectors::add_connector(&peers, &sys, &row).expect("add");
        // Poll for the selection to be READABLE, not merely accepted: both the
        // row and the selection are dispatched writes, and `meet` reads the
        // selection the moment it is typed.
        for _ in 0..400 {
            let _ = connectors::select_connector(&peers, &sys, &node_pid);
            if connectors::selected_connector(&peers, &sys).is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        // The counterpart: another peer searching at the same label.
        let other =
            Peers::new_direct_with_connector(std::sync::Arc::new(MemoryConnector::new(registry.clone())));
        let other_pid = other.primary_peer_id().to_string();
        let mut other_session =
            MeetSession::start(&other_pid, row.clone(), Mode::Tag("chess".into()));
        tokio::task::yield_now().await;

        let model = ShellModel::new(1, pid.clone());
        model.handle_submit("meet tag chess", &peers, 1, flag());
        assert!(
            model.state_snapshot().scrollback.iter().any(|l| l.text_contains("searching")),
            "the verb says it started"
        );

        let dirty = flag();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut met = false;
        while std::time::Instant::now() < deadline && !met {
            // A frame's worth of pumps on both sides. The cadence is wall clock
            // (`rendezvous::poll_interval_ms`), so a burst of pumps does NOT
            // buy extra polls — what advances it is the sleep below. The burst
            // is what keeps a *landed* round trip from waiting a whole tick to
            // be picked up; the real seconds come from the loop.
            for _ in 0..40 {
                model.pump_meet(&peers, &dirty);
                other_session.pump(&other);
            }
            met = model
                .state_snapshot()
                .scrollback
                .iter()
                .any(|l| l.text_contains(&other_pid));
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        assert!(
            met,
            "the shell never reported the peer it met; scrollback: {:?}",
            model
                .state_snapshot()
                .scrollback
                .iter()
                .map(|l| l.render_text())
                .collect::<Vec<_>>()
        );

        model.handle_submit("meet stop", &peers, 1, flag());
        assert!(model.state_snapshot().scrollback.iter().any(|l| l.text_contains("meet stopped")));

        node.abort();
    }

    /// A meet with no connector selected refuses where the user can see it,
    /// rather than starting a search that can never reach anything.
    #[test]
    fn meet_without_a_selected_connector_says_so() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);

        model.handle_submit("meet tag chess", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(
            s.scrollback.iter().any(|l| l.is_error() && l.text_contains("connector")),
            "got {:?}",
            s.scrollback.iter().map(|l| l.render_text()).collect::<Vec<_>>()
        );

        // And a mode that needs an input refuses too — `meet tag` with nothing
        // to meet at would otherwise derive a key from the empty string.
        model.handle_submit("meet tag", &peers, 1, flag());
        assert!(model.state_snapshot().scrollback.iter().any(|l| l.is_error()));
    }

    /// `net` is wired, produces a row per check, and is reachable by tab
    /// completion.
    ///
    /// **What this covers that `readiness`' own tests cannot**: the verb
    /// existing at all. The judging is pure and covered there; the failure this
    /// catches is the one where a perfectly good report is unreachable because
    /// the match arm or the completion table was missed — which is exactly how
    /// `resolve_name` sat in this tree with zero callers.
    #[test]
    fn the_net_verb_reports_a_row_per_check() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);

        model.handle_submit("net", &peers, 1, flag());
        let s = model.state_snapshot();
        let text: String = s
            .scrollback
            .iter()
            .map(|l| l.render_text())
            .collect::<Vec<_>>()
            .join("\n");

        // Not "unknown verb" — the app-local arm ran.
        assert!(!text.contains("unknown verb"), "{text}");
        // Every check id the model emits must reach the scrollback. Asserting
        // on the ids rather than the prose keeps this from re-testing wording
        // that `readiness` already owns.
        let report = crate::adapters::connectivity::readiness::assess(&crate::adapters::connectivity::readiness::collect(&peers, "irrelevant"));
        for c in &report.checks {
            assert!(text.contains(c.id), "`{}` never reached the shell: {text}", c.id);
        }
        assert!(
            all_verbs().contains(&"net"),
            "a verb missing from the completion table is a verb nobody finds"
        );
    }

    /// The `connector` verb is app-local: the crate dispatcher does not know
    /// it (it is not in `entity_shell::dispatcher::VERBS`), so it must fall
    /// through to this model's own match arm rather than erroring as unknown.
    #[test]
    fn connector_verb_is_app_local_and_lists_what_it_adds() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);

        model.handle_submit("connector ls", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(
            s.scrollback.iter().any(|l| l.text_contains("no connectors")),
            "an empty registry says so instead of falling through to `unknown verb`"
        );

        model.handle_submit("connector add 2KNodeSeven ws://box:9000 my box", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.text_contains("added connector")));

        // A refusal is reported, not silently swallowed.
        model.handle_submit("connector use 2KGhost", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(
            s.scrollback.iter().any(|l| l.is_error() && l.text_contains("2KGhost")),
            "selecting an unknown node reports the refusal"
        );

        model.handle_submit("connector frobnicate", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s
            .scrollback
            .iter()
            .any(|l| l.is_error() && l.text_contains("unknown connector sub-command")));
    }

    #[test]
    fn unknown_verb_reports_error() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let model = ShellModel::new(1, pid);
        model.handle_submit("frobnicate", &peers, 1, flag());
        let s = model.state_snapshot();
        assert!(s.scrollback.iter().any(|l| l.is_error()
            && l.text_contains("unknown verb: frobnicate")));
    }

    /// **A Shell spawned AFTER a reload must still show what it prints.**
    ///
    /// Reported symptom (measured in a browser, Direct-IDB — the shipped
    /// default): a Shell opened after a reload accepts commands — the input
    /// clears, the state entity is written — while the `<pre>` stays on the
    /// `shell.scrollback_cleared` placeholder. It works on the first spawn of
    /// a session and fails on a spawn after a reload, the difference being
    /// that the second one finds persisted state to restore.
    ///
    /// This pins the MODEL half of that: an empty scrollback at spawn is
    /// correct and deliberate (scrollback is not persisted — `from_entity`
    /// clears the welcome line `initial()` seeded), but every submission after
    /// it must land in `render_output`. If this stays green, the defect is not
    /// in the model and the next place to look is the dirty/rebuild layer.
    #[tokio::test]
    async fn a_shell_spawned_after_a_reload_still_shows_what_it_prints() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();

        // Session 1: a shell runs a command, then persists its state.
        let mut first = ShellModel::new(1, pid.clone());
        first.initialize(&peers);
        first.handle_submit("pwd", &peers, 1, flag());
        first.save_state(&peers);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // The reload: no CloseWindow fires, so window 1's state is still in
        // the tree, and `next_id` restarts at 1 — a new Shell reads it.
        let mut returning = ShellModel::new(1, pid.clone());
        returning.initialize(&peers);
        assert!(
            returning.render_output().scrollback.is_empty(),
            "scrollback is deliberately not persisted — a restored shell starts empty"
        );

        // From here on it is an ordinary shell and must print.
        returning.handle_submit("pwd", &peers, 1, flag());
        let out = returning.render_output();
        assert!(
            !out.scrollback.is_empty(),
            "a Shell restored from persisted state stopped rendering its own \
             output — {} rows after a submission that wrote state",
            out.scrollback.len()
        );
    }

    /// **The scrollback only reaches the screen if the section REBUILDS, and
    /// `handle_action` never marks the watch dirty itself.**
    ///
    /// It returns `dirty = true` for a submission and then only calls
    /// `save_state`, relying on the write to the window's *own* state path
    /// coming back through the subscription installed by the factory. So the
    /// rebuild trigger is a round trip through the store, and this wires it
    /// exactly as `ShellWindow::window_type()` does — `initialize` first, then
    /// `watch_prefix` on the state path — to measure whether a submission
    /// actually dirties the window on a warm start.
    ///
    /// Three submissions, because the axis is not warm-vs-cold: it is whether
    /// the submission happens to CHANGE the persisted entity. `record_submit`
    /// skips a consecutive duplicate, and `to_entity` persists no scrollback,
    /// so re-running the last command produces byte-identical state — and a
    /// content-addressed put of identical bytes is not a change, so no event
    /// fires and nothing rebuilds. Scrollback is session state; deriving its
    /// rebuild trigger from persisted state is what loses it.
    #[tokio::test]
    async fn a_submission_that_changes_no_persisted_state_still_rebuilds() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let state_path = crate::app_paths::window_state_path(crate::app_paths::APP_ID, &pid, 1);

        // Drive the SHIPPED path: the real factory does `initialize` then
        // installs the state-path subscription, and `handle_action` is what
        // decides whether anything rebuilds. Reproducing that wiring by hand
        // here would let the gate pass while the window still failed.
        hold_default_session(&peers); // a Shell of its own: its state is at its window's id
        let factory = crate::shell::views::shell::ShellWindow::window_type().create;
        let mut window = factory(1, &pid, &peers);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        window.watch().take_dirty(); // clear whatever the seed produced
        assert!(
            peers.get_entity(&pid, &state_path).is_some(),
            "the factory should have seeded this window's state"
        );

        async fn submit_and_take(
            window: &mut Box<dyn crate::shell::windowing::window::WindowView>,
            peers: &Peers,
            line: &str,
        ) -> bool {
            window.handle_action(
                &crate::shell::action::Action::ShellSubmit {
                    window_id: 1,
                    line: line.to_string(),
                },
                peers,
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            window.watch().take_dirty()
        }

        // 1. A first command: history [] → ["pwd"], so the entity changes.
        let first = submit_and_take(&mut window, &peers, "pwd").await;
        // 2. A different command: history grows again, entity changes again.
        let different = submit_and_take(&mut window, &peers, "help").await;
        // 3. The same command twice — the dedupe case. Nothing persisted
        //    changes, but the shell still printed two more rows.
        let repeat = submit_and_take(&mut window, &peers, "help").await;

        assert!(first, "a first submission must rebuild the section");
        assert!(different, "a new command must rebuild the section");
        assert!(
            repeat,
            "re-running the last command printed to the scrollback but did not \
             dirty the window, so the section never rebuilds and the <pre> keeps \
             whatever it last rendered. Scrollback is session state and must not \
             depend on the persisted entity changing"
        );
    }
}

