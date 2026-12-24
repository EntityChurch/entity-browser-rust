//! Egui-side adapters implementing the `entity_shell` crate's
//! `PeerBinding` + `SelectionSink` traits.
//!
//! The crate stays peer-router-agnostic; this module is the seam where
//! our multi-SDK `Peers` type meets the trait surface verbs see.

use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;

use entity_shell::{
    AppActionSink, EntityRead, PeerBinding, PeerMode, QueryMatch, QueryResults,
    SelectionSink, ShellRequest, TailInfo, TreeListingEntry,
};

use crate::adapters::entity::peers::Peers;
use crate::shell::windowing::window::WindowId;
use super::model::TailEntry;

/// `PeerBinding` impl backed by `&Peers`. Constructed per verb call;
/// holds borrowed references and the bound peer id.
///
/// Connected-peer enumeration goes through the app-tier
/// `connections::read_connected` registry — that is the source of
/// truth for "currently connected remotes" in this app (the SDK pool
/// is internal).
pub struct PeersBinding<'a> {
    peers: &'a Peers,
    bound_peer: &'a str,
}

impl<'a> PeersBinding<'a> {
    pub fn new(peers: &'a Peers, bound_peer: &'a str) -> Self {
        Self { peers, bound_peer }
    }
}

impl<'a> PeerBinding for PeersBinding<'a> {
    fn peer_id(&self) -> &str {
        self.bound_peer
    }

    fn primary_peer_id(&self) -> String {
        self.peers.primary_peer_id().to_string()
    }

    fn peer_ids(&self) -> Vec<String> {
        self.peers.peer_ids()
    }

    fn connected_peers(&self) -> Vec<String> {
        crate::adapters::connectivity::connections::read_connected(self.peers)
    }

    fn peer_label(&self, peer_id: &str) -> Option<String> {
        self.peers
            .peer_metadata(peer_id)
            .and_then(|m| m.label)
    }

    fn tree_listing(&self, peer_id: &str, prefix: &str) -> Vec<TreeListingEntry> {
        self.peers
            .tree_listing(peer_id, prefix)
            .into_iter()
            .map(|e| TreeListingEntry { path: e.path })
            .collect()
    }

    fn get_entity(&self, peer_id: &str, path: &str) -> Option<EntityRead> {
        self.peers
            .get_entity(peer_id, path)
            .map(|e| EntityRead {
                entity_type: e.entity_type,
                data: e.data,
                content_hash: e.content_hash.to_string(),
            })
    }

    /// From the header (`B-153`): on the Direct arm a large body is on disk and
    /// `get_entity` cannot read it synchronously, which `cat` must not call
    /// *not found*.
    fn entity_header(&self, peer_id: &str, path: &str) -> Option<(String, u64)> {
        self.peers.entity_header(peer_id, path).map(|h| (h.entity_type, h.size))
    }

    /// What `cat` awaits when the synchronous read misses (`B-168`): since core
    /// step 5 (e) every body is on disk after a boot, so a small note's first
    /// read is a disk read, and the copy answers *loading*. Both arms through
    /// [`crate::adapters::entity::dispatch_handle::DispatchHandle::load_at`]. Native keeps the trait's
    /// default: a native store answers the synchronous read at once.
    #[cfg(target_arch = "wasm32")]
    fn load_entity(
        &self,
        peer_id: &str,
        path: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Option<EntityRead>, String>> {
        let writer = self.peers.dispatch_handle(peer_id);
        let path = path.to_string();
        Box::pin(async move {
            let Some(writer) = writer else { return Ok(None) };
            writer
                .load_at(&path)
                .await
                .map(|read| {
                    read.map(|e| EntityRead {
                        entity_type: e.entity_type,
                        data: e.data,
                        content_hash: e.content_hash.to_string(),
                    })
                })
                .map_err(|e| e.to_string())
        })
    }

    fn primary_arm(&self) -> &'static str {
        if self.peers.primary_is_direct() {
            "Direct" // i18n-ignore — SDK arm identifier, not UI text
        } else {
            "Worker" // i18n-ignore — SDK arm identifier, not UI text
        }
    }

    fn remove_connection(&self, peer_id: &str) {
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(self.peers);
        connections.remove(peer_id);
    }

    fn connect_peer(
        &self,
        from_peer: &str,
        address: String,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<String, String>> {
        // Wrap `Peers::connect_peer` so success updates the local
        // connections registry before returning the remote pid (the
        // existing verb did this inline; crate-side connect verb just
        // forwards the success).
        let connect_fut = self.peers.connect_peer(from_peer, address.clone());
        let connections = crate::adapters::connectivity::connections::ConnectionsWriter::new(self.peers);
        Box::pin(async move {
            match connect_fut.await {
                Ok(remote_pid) => {
                    // Remember the address that worked → one-tap reconnect (§13.2).
                    connections.add(&remote_pid);
                    Ok(remote_pid)
                }
                Err(e) => Err(e),
            }
        })
    }

    fn put_entity(
        &self,
        peer_id: &str,
        path: &str,
        entity_type: &str,
        params_text: Option<String>,
    ) -> Result<(), String> {
        // Body: parsed JSON → CBOR bytes (embedding owns the parser).
        // Empty body becomes a CBOR null.
        let data = match params_text {
            Some(text) => super::model::parse_json_to_ecf(&text)
                .map_err(|e| format!("invalid JSON body: {}", e))?, // i18n-ignore — shell command error (§6)
            None => entity_ecf::to_ecf(&entity_ecf::Value::Null),
        };
        let entity = entity_entity::Entity::new(entity_type, data)
            .map_err(|e| format!("entity construction failed: {}", e))?; // i18n-ignore — shell command error (§6)
        self.peers.dispatch_write(peer_id, path.to_string(), entity);
        Ok(())
    }

    /// What `put` awaits and reports (`B-176`, the `put` half of `B-170`): *kept*,
    /// or the failure, both arms, through
    /// [`crate::adapters::entity::dispatch_handle::DispatchHandle::put`], which answers only once
    /// the write is committed. Fire-and-forget printed `put: <path>` whatever
    /// happened.
    fn put_entity_awaited(
        &self,
        peer_id: &str,
        path: &str,
        entity_type: &str,
        params_text: Option<String>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<bool, String>> {
        let entity = match params_text
            .map(|text| super::model::parse_json_to_ecf(&text).map_err(|e| format!("invalid JSON body: {}", e))) // i18n-ignore — shell command error (§6)
            .unwrap_or_else(|| Ok(entity_ecf::to_ecf(&entity_ecf::Value::Null)))
            .and_then(|data| {
                entity_entity::Entity::new(entity_type, data)
                    .map_err(|e| format!("entity construction failed: {}", e)) // i18n-ignore — shell command error (§6)
            }) {
            Ok(e) => e,
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let Some(handle) = self.peers.dispatch_handle(peer_id) else {
            let peer_id = peer_id.to_string();
            return Box::pin(async move { Err(format!("no peer {peer_id} on this page")) }); // i18n-ignore — shell command error (§6)
        };
        let writing = handle.put(path.to_string(), entity);
        Box::pin(async move { writing.await.map(|()| true).map_err(String::from) })
    }

    fn remove_entity(&self, peer_id: &str, path: &str) {
        self.peers.dispatch_remove(peer_id, path.to_string());
    }

    /// What `rm` awaits and reports (`B-170`): *removed* or *nothing there*,
    /// both arms, through [`crate::adapters::entity::dispatch_handle::DispatchHandle::remove_reporting`].
    /// It was fire-and-forget, so a remove of a path not in the bound peer's
    /// tree printed `rm: <path>` and removed nothing.
    fn remove_entity_awaited(
        &self,
        peer_id: &str,
        path: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Option<bool>, String>> {
        let Some(handle) = self.peers.dispatch_handle(peer_id) else {
            let peer_id = peer_id.to_string();
            return Box::pin(async move { Err(format!("no peer {peer_id} on this page")) }); // i18n-ignore — shell command error (§6)
        };
        let removing = handle.remove_reporting(path.to_string());
        Box::pin(async move { removing.await.map(Some).map_err(String::from) })
    }

    fn query(
        &self,
        peer_id: &str,
        type_filter: &str,
        limit: usize,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<QueryResults, String>> {
        let expr = crate::shell::views::query_console::model::build_expression_from_fields(
            type_filter,
            "",
            "",
            "",
            &limit.to_string(),
            false,
        );
        let fut = self.peers.query(peer_id, expr);
        Box::pin(async move {
            match fut.await {
                Ok(results) => Ok(QueryResults {
                    matches: results
                        .matches
                        .into_iter()
                        .map(|m| QueryMatch {
                            path: m.path,
                            entity_type: m.entity_type,
                        })
                        .collect(),
                    total: results.total as usize,
                    has_more: results.has_more,
                }),
                Err(e) => Err(e),
            }
        })
    }

    fn count(
        &self,
        peer_id: &str,
        type_filter: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<usize, String>> {
        let expr = crate::shell::views::query_console::model::build_expression_from_fields(
            type_filter, "", "", "", "", false,
        );
        let fut = self.peers.count(peer_id, expr);
        Box::pin(async move {
            match fut.await {
                Ok(n) => Ok(n as usize),
                Err(e) => Err(e),
            }
        })
    }

    fn execute(
        &self,
        peer_id: &str,
        handler_uri: String,
        operation: String,
        params_text: Option<String>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<String, String>> {
        // Parse JSON params here (embedding-side, per the crate's
        // PeerBinding::execute contract). Failures become user-facing
        // strings; the verb wraps these in a `Dispatch::Failed` chunk.
        let params = match params_text {
            None => None,
            Some(text) => match super::model::parse_json_params(&text) {
                Ok(entity) => Some(entity),
                Err(e) => {
                    return Box::pin(async move { Err(format!("invalid JSON params: {}", e)) }); // i18n-ignore — shell command error (§6)
                }
            },
        };
        let req = crate::adapters::entity::ops::ExecuteRequest {
            peer_id: peer_id.to_string(),
            handler_uri,
            operation,
            params,
            resource: None,
        };
        let fut = crate::adapters::entity::ops::execute(self.peers, req);
        Box::pin(async move {
            match fut.await {
                Ok(resp) => Ok(resp.summary),
                Err(e) => Err(e),
            }
        })
    }

    // -------------------------------------------------------------------
    // Compute wire-up — per the core-Rust shell-verb guide.
    // Arm-agnostic: all five verbs route through the `Peers` L1 router
    // (`execute`/`query`/`get_entity_async`), so they work on a Worker-arm
    // peer (durable default) as well as Direct. The compute wire contract
    // (param/opts build + result decode) lives in `entity_sdk::compute` —
    // the same source of truth the typed Direct-arm `ComputeOps` uses, so
    // there is no app-side reimplementation of the decode. eval/install/
    // uninstall dispatch EXECUTE; list runs an L1 query for the subgraph
    // metadata; show reads the one metadata entity on demand.
    // -------------------------------------------------------------------

    fn compute_eval(
        &self,
        peer_id: &str,
        expr_path: String,
        budget: Option<u64>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<String, String>> {
        let (params, opts) =
            entity_sdk::compute::eval_request(expr_path, entity_sdk::EvalOptions { budget });
        let fut = self.peers.execute(
            peer_id,
            entity_sdk::compute::HANDLER.to_string(),
            entity_sdk::compute::OP_EVAL.to_string(),
            params,
            opts,
        );
        Box::pin(async move {
            let result = fut.await?;
            let eval = entity_sdk::compute::finish_eval(result).map_err(|e| e.to_string())?;
            Ok(format_compute_eval_result(eval))
        })
    }

    fn compute_install(
        &self,
        peer_id: &str,
        root_expression_path: String,
        result_path: Option<String>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<(String, String), String>> {
        let (params, opts) = entity_sdk::compute::install_request(
            root_expression_path,
            entity_sdk::InstallOptions { result_path },
        );
        let fut = self.peers.execute(
            peer_id,
            entity_sdk::compute::HANDLER.to_string(),
            entity_sdk::compute::OP_INSTALL.to_string(),
            params,
            opts,
        );
        Box::pin(async move {
            let result = fut.await?;
            let r = entity_sdk::compute::finish_install(result).map_err(|e| e.to_string())?;
            Ok((r.subgraph_path, r.result_path))
        })
    }

    fn compute_uninstall(
        &self,
        peer_id: &str,
        subgraph_path: String,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<(), String>> {
        let (params, opts) = entity_sdk::compute::uninstall_request(subgraph_path);
        let fut = self.peers.execute(
            peer_id,
            entity_sdk::compute::HANDLER.to_string(),
            entity_sdk::compute::OP_UNINSTALL.to_string(),
            params,
            opts,
        );
        Box::pin(async move {
            let result = fut.await?;
            entity_sdk::compute::finish_uninstall(result).map_err(|e| e.to_string())
        })
    }

    fn compute_list(
        &self,
        peer_id: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Vec<(String, String, String)>, String>>
    {
        // Worker-arm `list` can't sync-read the store, so resolve it as an
        // L1 query for the subgraph metadata entities the install handler
        // writes under `system/compute/processes/`. `include_entities`
        // brings each metadata entity back inline (one round-trip) so we
        // decode via the SDK's `decode_subgraph_entity` — same parse the
        // Direct-arm `ComputeOps::list` uses.
        let prefix = format!("/{}/{}", peer_id, entity_sdk::compute::PROCESSES_PREFIX);
        let expr = crate::shell::views::query_console::model::build_expression_from_fields(
            "system/compute/subgraph", // type_filter
            &prefix,                   // path_prefix
            "",                        // ref_filter
            "",                        // path_filter
            "1000",                    // limit
            true,                      // include_entities
        );
        let fut = self.peers.query(peer_id, expr);
        Box::pin(async move {
            let results = fut.await?;
            let rows = results
                .matches
                .into_iter()
                .filter_map(|m| {
                    let entity = m.entity?;
                    let s = entity_sdk::compute::decode_subgraph_entity(&m.path, &entity)?;
                    Some((s.subgraph_path, s.root_expression_path, s.status))
                })
                .collect();
            Ok(rows)
        })
    }

    fn compute_show(
        &self,
        peer_id: &str,
        subgraph_path: String,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Option<Vec<(String, String)>>, String>>
    {
        let qualified = if subgraph_path.starts_with('/') {
            subgraph_path
        } else {
            format!("/{}/{}", peer_id, subgraph_path)
        };
        let fut = self.peers.get_entity_async(peer_id, &qualified);
        Box::pin(async move {
            let Some(entity) = fut.await? else {
                return Ok(None);
            };
            let Some(s) = entity_sdk::compute::decode_subgraph_entity(&qualified, &entity) else {
                return Ok(None);
            };
            Ok(Some(vec![
                ("subgraph".into(), s.subgraph_path),
                ("root expression".into(), s.root_expression_path), // i18n-ignore — shell command output field name (design §6)
                ("result path".into(), s.result_path), // i18n-ignore — shell command output field name (design §6)
                ("status".into(), s.status),
                ("installed by".into(), short_hash(&s.installed_by)), // i18n-ignore — shell command output field name (design §6)
                (
                    "installation grant".into(), // i18n-ignore — shell command output field name (design §6)
                    short_hash(&s.installation_grant),
                ),
            ]))
        })
    }

    fn bootstrap_identity(
        &self,
        peer_id: &str,
        threshold: usize,
        label: Option<String>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Vec<(String, String)>, String>>
    {
        let ctx = match self.peers.direct_peer_context(peer_id) {
            Ok(c) => c,
            Err(_) => {
                return Box::pin(async move {
                    Err("bootstrap: not supported on Worker-arm peer".into()) // i18n-ignore — shell command error (§6)
                })
            }
        };
        let opts = entity_sdk::BootstrapOptions {
            quorum_threshold: threshold,
            label,
            ..entity_sdk::BootstrapOptions::default()
        };
        let fut = ctx.identity().bootstrap(opts);
        Box::pin(async move {
            fut.await
                .map(format_bootstrap_result)
                .map_err(|e| e.to_string())
        })
    }

    fn bootstrap_status(
        &self,
        peer_id: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Vec<(String, String)>, String>> {
        let Ok(ctx) = self.peers.direct_peer_context(peer_id) else {
            return Box::pin(async { Ok(Vec::new()) });
        };
        let fut = ctx.identity().bootstrap_status();
        Box::pin(async move {
            let s = fut.await.map_err(|e| e.to_string())?;
            let mut rows = vec![
                ("bootstrapped".into(), s.bootstrapped.to_string()),
                ("identity".into(), short_hash(&s.identity_hash)),
            ];
            if let Some(q) = s.quorum_id {
                rows.push(("quorum".into(), short_hash(&q)));
            }
            if let Some(p) = s.peer_config_path {
                rows.push(("peer config".into(), p)); // i18n-ignore — diagnostic table row key (§6)
            }
            Ok(rows)
        })
    }

    fn export_identity_bundle(
        &self,
        peer_id: &str,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Vec<u8>, String>> {
        let Ok(ctx) = self.peers.direct_peer_context(peer_id) else {
            return Box::pin(async {
                Err("bootstrap export: not supported on Worker-arm peer".into()) // i18n-ignore — shell command error (§6)
            });
        };
        let fut = ctx.identity().export_bundle();
        Box::pin(async move {
            let bundle = fut.await.map_err(|e| e.to_string())?;
            bundle.to_cbor().map_err(|e| e.to_string())
        })
    }

    fn restore_identity_bundle(
        &self,
        peer_id: &str,
        bundle_cbor: Vec<u8>,
    ) -> entity_shell::runtime::BoxFuture<'static, Result<Vec<(String, String)>, String>>
    {
        let bundle = match entity_sdk::IdentityBundle::from_cbor(&bundle_cbor) {
            Ok(b) => b,
            Err(e) => {
                return Box::pin(async move { Err(format!("bundle decode: {}", e)) })
            }
        };
        let ctx = match self.peers.direct_peer_context(peer_id) {
            Ok(c) => c,
            Err(_) => {
                return Box::pin(async move {
                    Err("bootstrap import: not supported on Worker-arm peer".into()) // i18n-ignore — shell command error (§6)
                })
            }
        };
        let fut = ctx.identity().restore_from_bundle(&bundle);
        Box::pin(async move {
            fut.await
                .map(format_bootstrap_result)
                .map_err(|e| e.to_string())
        })
    }
}

fn short_hash(h: &entity_hash::Hash) -> String {
    let hex = hex_encode(h.to_bytes());
    if hex.len() >= 8 {
        format!("{}…{}", &hex[..4], &hex[hex.len() - 4..])
    } else {
        hex
    }
}

fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

fn format_compute_eval_result(r: entity_sdk::ComputeEvalResult) -> String {
    use entity_sdk::ComputeValue;
    let v = match &r.value {
        ComputeValue::Null => "Null".to_string(), // i18n-ignore — value rendering, not UI text
        ComputeValue::Bool(b) => format!("Bool({})", b),
        ComputeValue::Int(n) => format!("Int({})", n),
        ComputeValue::Uint(n) => format!("Uint({})", n),
        ComputeValue::Float(f) => format!("Float({})", f),
        ComputeValue::Bytes(b) => format!("Bytes({} bytes)", b.len()),
        ComputeValue::Text(s) => format!("Text({:?})", s),
        ComputeValue::Hash(h) => format!("Hash({})", short_hash(h)),
        ComputeValue::Array(a) => format!("Array({} elems)", a.len()),
        ComputeValue::Map(m) => format!("Map({} pairs)", m.len()),
        ComputeValue::Entity(e) => format!("Entity({})", e.entity_type),
        ComputeValue::Closure(e) => format!("Closure({})", e.entity_type),
        ComputeValue::Error(e) => format!("Error({})", e.entity_type),
    };
    format!(
        "  value: {}\n  entity type: {}", // i18n-ignore — shell value dump (§6)
        v, r.result_entity.entity_type
    )
}

fn format_bootstrap_result(r: entity_sdk::BootstrapResult) -> Vec<(String, String)> {
    use entity_sdk::BootstrapResult::*;
    match r {
        AlreadyBootstrapped { identity_hash, quorum_id } => vec![
            ("status".into(), "already bootstrapped".into()), // i18n-ignore — shell command output field name (design §6)
            ("identity".into(), short_hash(&identity_hash)),
            ("quorum".into(), short_hash(&quorum_id)),
        ],
        Bootstrapped {
            identity_hash,
            quorum_id,
            controller_cert,
            peer_config_path,
            issued_caps,
        } => {
            let mut rows = vec![
                ("status".into(), "bootstrapped".into()),
                ("identity".into(), short_hash(&identity_hash)),
                ("quorum".into(), short_hash(&quorum_id)),
                ("controller cert".into(), short_hash(&controller_cert)), // i18n-ignore — shell command output field name (design §6)
                ("peer config".into(), peer_config_path), // i18n-ignore — diagnostic table row key (§6)
            ];
            if !issued_caps.is_empty() {
                rows.push((
                    "issued caps".into(), // i18n-ignore — shell command output field name (design §6)
                    issued_caps
                        .iter()
                        .map(short_hash)
                        .collect::<Vec<_>>()
                        .join(", "),
                ));
            }
            rows
        }
    }
}

/// `SelectionSink` impl that publishes through the app's
/// `selection::publish_entity_selection` (writes both per-panel and
/// app-aggregate slots).
pub struct PanelSelectionSink<'a> {
    peers: &'a Peers,
    peer_id: &'a str,
    window_id: WindowId,
}

impl<'a> PanelSelectionSink<'a> {
    pub fn new(peers: &'a Peers, peer_id: &'a str, window_id: WindowId) -> Self {
        Self { peers, peer_id, window_id }
    }
}

impl<'a> SelectionSink for PanelSelectionSink<'a> {
    fn publish(&self, path: &str) {
        crate::shell::windowing::selection::publish_entity_selection(
            self.peers,
            self.peer_id,
            self.window_id,
            path,
        );
    }
}

/// `AppActionSink` impl that pushes `ShellRequest` variants onto the
/// shell window's `pending_out` queue as the embedding-side `Action`
/// variants. Also exposes the WINDOW_TYPES catalog for `open` and
/// reads `ShellModel::tails` for `tails`.
pub struct ShellActionSink<'a> {
    pending: &'a Mutex<Vec<crate::shell::action::Action>>,
    window_id: WindowId,
    tails_handle: Arc<Mutex<Vec<TailEntry>>>,
}

impl<'a> ShellActionSink<'a> {
    pub fn new(
        pending: &'a Mutex<Vec<crate::shell::action::Action>>,
        window_id: WindowId,
        tails_handle: Arc<Mutex<Vec<TailEntry>>>,
    ) -> Self {
        Self { pending, window_id, tails_handle }
    }
}

impl<'a> AppActionSink for ShellActionSink<'a> {
    fn submit(&self, request: ShellRequest) {
        let action = match request {
            ShellRequest::SpawnWindow { type_name, peer_id } => {
                // SpawnWindow's `type_name` is `&'static str` — look
                // up the crate-resolved name against our static list.
                let resolved = resolve_static_window_name(&type_name)
                    .unwrap_or("Shell"); // i18n-ignore — identity key; mirrors WindowType.name
                crate::shell::action::Action::SpawnWindow {
                    type_name: resolved,
                    peer_id,
                    // `window open <type>` names a window, never a subject —
                    // the shell's aimed verb is `name open`, which routes
                    // through `open_target` and does not come through here.
                    target: None,
                }
            }
            ShellRequest::CreatePeer { mode, label } => {
                let app_mode = match mode {
                    PeerMode::Frontend => crate::base::peer_mode::PeerMode::Frontend,
                    PeerMode::BackendMemory => crate::base::peer_mode::PeerMode::BackendMemory,
                    PeerMode::BackendOpfs => crate::base::peer_mode::PeerMode::BackendOpfs,
                };
                crate::shell::action::Action::CreatePeerWithMode { label, mode: app_mode }
            }
            ShellRequest::DeletePeer { peer_id } => {
                crate::shell::action::Action::DeletePeer(peer_id)
            }
            ShellRequest::RenamePeer { peer_id, label } => {
                crate::shell::action::Action::RenamePeer { peer_id, label }
            }
            ShellRequest::InstallTail { prefix } => crate::shell::action::Action::ShellTail {
                window_id: self.window_id,
                prefix,
            },
            ShellRequest::UninstallTail { target } => {
                // Flip active flags inline on the tails list; no
                // app-tier Action is needed because subscription
                // teardown is signaled by the atomic the callback
                // observes.
                let entries = self.tails_handle.lock().unwrap();
                for t in entries.iter() {
                    if target == "all" || t.prefix == target {
                        t.active.store(false, Ordering::Relaxed);
                    }
                }
                return;
            }
        };
        self.pending.lock().unwrap().push(action);
    }

    fn list_tails(&self) -> Vec<TailInfo> {
        self.tails_handle
            .lock()
            .unwrap()
            .iter()
            .map(|t| TailInfo {
                prefix: t.prefix.clone(),
                active: t.active.load(Ordering::Relaxed),
            })
            .collect()
    }

    fn available_windows(&self) -> Vec<String> {
        super::model::WINDOW_TYPES.iter().map(|s| s.to_string()).collect()
    }

    fn resolve_window_name(&self, input: &str) -> Option<String> {
        super::model::resolve_window_name(input).map(|s| s.to_string())
    }
}

fn resolve_static_window_name(name: &str) -> Option<&'static str> {
    super::model::WINDOW_TYPES.iter().copied().find(|s| *s == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⛔ `B-153`: `cat` of a held large entity on the Direct arm (its body on
    /// disk) describes it from the header; it said *not found*.
    #[test]
    fn cat_of_a_large_entity_on_disk_describes_it_not_missing() {
        let cold = Arc::new(entity_store::testing::ColdBodiesStore::new());
        let (peers, pid) = Peers::new_direct_over_store(cold.clone());
        let big = entity_entity::Entity::new("app/app-save", entity_ecf::to_ecf(&ciborium::Value::Bytes(vec![7u8; 4097]))).unwrap();
        cold.make_cold(big.content_hash);
        let path = format!("/{pid}/app/test/big");
        // Awaited: a seed is kept before it is seen (`B-178` step 5).
        crate::domain::feed::feed_read::block_on(peers.put_and_wait(&pid, &path, big, 0)).expect("the fixture is kept");
        let binding = PeersBinding::new(&peers, &pid);
        match entity_shell::verbs::cat::cat_op(&binding, &path).expect("held") {
            entity_shell::VerbOutput::Entity(v) => {
                assert_eq!(v.entity_type, "app/app-save");
                assert_eq!(v.byte_len, 4100, "4097 bytes and their ECF byte-string header");
            }
            other => panic!("{other:?}"),
        }
    }
}
