//! ⭐ **A shell on this host, for the manager — `host/process`, served only when the person asks**
//! (`B-375`; `EXTENSION-HOST-PROCESS` DRAFT 1 + Amendments 1–4, core-rust `entity-sdk-process`).
//!
//! The terminal pane in the window is one caller of `host/process`, the extension the kernel seat
//! built: `spawn` a program attached to a pseudo-terminal, `input` in the caller's `seq` order,
//! `resize`, `signal`, and the output as an append log under the process record. This module only
//! decides **whether B serves it and to whom**:
//!
//! - **Off by default** (`persistence::DEFAULT_TERMINAL`), turned on by the `terminal` host setting.
//!   On restart, like the rendezvous: the bridge is installed and the grant seeded when B is built.
//! - **One program, named literally** (13.3, 16.4): this host's shell, resolved once at start
//!   ([`shell_program`]). The bridge starts nothing its caller's grant does not name, so the grant
//!   is the whole of what the pane can start. (A grant means what it says, Am. 5 / arch `-13-l`:
//!   `"*"` would name any program, and this grant never says it.)
//! - **To the manager only**, as entries in its one policy entry ([`grant_entries`]). ⚠ A shell is
//!   everything the account B runs as can do (§4.3): the setting's own words say so, and it is never
//!   part of what the manager confers to another peer by default (it is not in `backend_auth`'s
//!   profiles).
//!
//! ⛔ **The peer's own act starts nothing** (§4.1): B cannot open a shell for itself, only a caller
//! presenting a grant can. Who may then type into it is whoever's grant covers its path with `input`
//! (16.3): the manager's entry here covers its processes, and gives nobody else anything.

use std::collections::BTreeMap;
use std::sync::Arc;

use entity_capability::{GrantEntry, IdScope, PathScope};
use entity_ecf::Value;
use entity_sdk::register_handler::RegisteredHandler;
use entity_sdk::PeerContext;
use entity_sdk_process::{OP_INPUT, OP_RESIZE, OP_SIGNAL, OP_SPAWN, OUTPUT_PATTERN, PATTERN};

/// **The shell a terminal starts**: `$SHELL` when it names an existing absolute path, else the
/// first of `/bin/bash`, `/bin/sh` that exists. `None` when there is none, and then B serves no
/// terminal and its record says why by not naming a program.
fn shell_program() -> Option<String> {
    let from_env = std::env::var("SHELL").ok().filter(|s| s.starts_with('/'));
    from_env
        .into_iter()
        .chain(["/bin/bash".to_string(), "/bin/sh".to_string()])
        .find(|p| std::path::Path::new(p).is_file())
}

/// What a running B holds while it serves `host/process`. **Hold it for the peer's lifetime**:
/// dropping the registration unregisters the handler.
pub struct Served {
    bridge: Arc<entity_sdk_process::Bridge>,
    _registered: RegisteredHandler,
    /// The program the manager's grant names.
    pub program: String,
}

impl Served {
    /// The orderly stop (§5.4): every process the bridge holds is ended and recorded `bridge`.
    /// Spawned by a stop, which cannot wait. `peer` is held to the end: the bridge holds its peer
    /// weakly, and the end records are written through it.
    pub fn shutdown(self, peer: Arc<PeerContext>) -> impl std::future::Future<Output = ()> + Send + 'static {
        let Served { bridge, _registered, .. } = self;
        async move {
            bridge.shutdown().await;
            drop(_registered);
            drop(peer);
        }
    }
}

/// Install the bridge on B. `Ok(None)` when this host has no shell to grant.
pub async fn install(ctx: &Arc<PeerContext>) -> Result<Option<Served>, String> {
    let Some(program) = shell_program() else {
        log::warn!("terminal: asked for, and this host has no shell at $SHELL, /bin/bash or /bin/sh");
        return Ok(None);
    };
    let bridge = Arc::new(entity_sdk_process::Bridge::new(ctx, entity_sdk_process::BridgeConfig::default()));
    let registered = entity_sdk_process::install_on(ctx, bridge.clone()).await?;
    log::info!("terminal: host/process served; the manager may start {program}");
    Ok(Some(Served { bridge, _registered: registered, program }))
}

/// **The manager's entries for a terminal**: `spawn`, `input`, `resize` and `signal` over its own
/// processes, for `program` only and with a terminal allowed (one entry, §4.1 and 13.3); and the
/// reads of a process's record and output log (`get`, `subscribe`), which are tree reads (15.7).
/// No `run`: a pane runs nothing to completion. ⛔ The log is not under the record (Am. 8 19.1:
/// `host/process-output/{prefix}{id}/output`), so the reads name both subtrees; the manager reads
/// every terminal on B, since a window spawns under the namespace itself.
pub fn grant_entries(backend_pid: &str, program: &str) -> Vec<GrantEntry> {
    let processes = format!("/{backend_pid}/{PATTERN}/*");
    let reads = vec![processes.clone(), format!("/{backend_pid}/{OUTPUT_PATTERN}/*")];
    let mut allowances = BTreeMap::new();
    allowances.insert("programs".to_string(), Value::Array(vec![Value::Text(program.to_string())]));
    allowances.insert("terminal".to_string(), Value::Bool(true));
    vec![
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec![PATTERN.into()]),
            resources: PathScope::new(vec![processes]),
            operations: IdScope::new([OP_SPAWN, OP_INPUT, OP_RESIZE, OP_SIGNAL].iter().map(|o| o.to_string()).collect()),
            peers: None,
            constraints: None,
            allowances: Some(allowances),
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/tree".into()]),
            resources: PathScope::new(reads.clone()),
            operations: IdScope::new(vec!["get".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
        GrantEntry {
            readable: true,
            handlers: PathScope::new(vec!["system/subscription".into()]),
            resources: PathScope::new(reads),
            operations: IdScope::new(vec!["subscribe".into(), "unsubscribe".into()]),
            peers: None,
            constraints: None,
            allowances: None,
        },
    ]
}
