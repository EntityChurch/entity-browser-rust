//! ⭐ **`app/host-settings:set` — ask the native peer to change one of its own settings, and its
//! record of them** (`B-376`; arch `-13-e` §3: *administering B is a caller with grants*).
//!
//! The native peer's settings (rendezvous node, port mapping, app server, log level) used to be
//! reachable only over Tauri IPC into `config.toml`, which is no tree path, so no grant could admit
//! anyone to them and only the WebView peer could change them (measured 12-13 (d): the manager
//! `403` on `system/config`). Now:
//!
//! - **The record** at [`record_path`] is B's own statement of each setting **and what is running
//!   because of it** (a rendezvous asked for and served, a port mapping asked for, the app server's
//!   URL or the reason it is not serving, the log level). B writes it at every start and after every
//!   change, so a peer granted `get`/`subscribe` on it reads the truth, never a copy.
//! - **The call**: a caller granted `set` on the record's path asks for one setting at a time.
//!   The kernel checks the grant before this body runs; the body only checks that the path is this
//!   peer's record and that the setting is one it knows.
//!
//! ## Why a handler, and not a write to the record
//!
//! Same reason as `app/folder-sync:join` (`entity_sdk_files::join_handler`): a setting is an ACT —
//! it binds a listener, asks a router for a door, or restarts the peer — and the peer does it, by
//! its own body, at a caller's request. A tree write would make the record both the ask and the
//! answer, and a write B could not apply would sit there looking applied.
//!
//! ## Two kinds of setting
//!
//! - **Live** (app server, log level): applied in the call; the answer is the record after it.
//! - **On restart** (rendezvous node, port mapping): both are decided when the peer is built, so the
//!   peer restarts. ⚠ **The caller's own connection is on the peer that restarts**: the body answers
//!   `restarting` first and the restart begins [`RESTART_AFTER`] later, so the answer leaves before
//!   the listener closes. If it does not, the record still says what happened: B rewrites it when it
//!   is back up.
//!
//! ⛔ **What is not here:** turning the native peer itself on or off, and quitting. Those act on the
//! process, not on the peer's data, and stay with the WebView peer through Tauri.
//!
//! ⚠ **PROVISIONAL names**, like `app/folder-sync`: nothing in arch's conventions names this
//! handler or its record; it is our host's, in our app's namespace (`-13-j` §4 reports it).

use std::sync::{Arc, Weak};

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
pub(crate) use entity_browser_host_settings::{record_path, HostSettingsRecord, Outcome, Setting, PATTERN, SET};
use entity_browser_host_settings::access::{self, FullAccess};
use entity_browser_host_settings::{decode_params, ANSWER_TYPE, SET_TYPE};
use entity_handler::{
    error_entity, require_single_resource_path, HandlerContext, HandlerResult, STATUS_BAD_REQUEST, STATUS_INTERNAL_ERROR,
};
use entity_sdk::register_handler::{HandlerBody, HandlerSpec, OperationSpec, RegisteredHandler};
use entity_sdk::PeerContext;

use crate::host::Backend;

/// How long after answering a restart begins (see the module doc).
pub const RESTART_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

/// Write B's record into its own tree. ⭐ **L0, on purpose**: B stating its own state is the peer's
/// own act, like the manager grant's seed (`manager_grant::seed_manager_grant`); no caller is
/// involved and no grant decides it.
pub async fn write_record(ctx: &PeerContext, peer_id: &str, record: &HostSettingsRecord) -> Result<(), String> {
    let entity = record.to_entity()?;
    ctx.store()
        .put_async(&record_path(peer_id), entity)
        .await
        .map(|_| ())
        .map_err(|e| format!("host-settings record not written: {e}"))
}

/// Register the handler on B. **Hold the returned handle for the peer's lifetime**: dropping it
/// unregisters. `host` is weak for the reason `start_spa_server`'s hint is: the host owns the peer
/// that owns this body.
pub async fn install_on(ctx: &Arc<PeerContext>, host: Weak<Backend>) -> Result<RegisteredHandler, String> {
    let spec = HandlerSpec::new(
        PATTERN,
        "host-settings",
        vec![
            OperationSpec::new(SET).with_input(SET_TYPE).with_output(ANSWER_TYPE),
            OperationSpec::new(access::GIVE_FULL_ACCESS).with_input(access::FULL_ACCESS_TYPE),
            OperationSpec::new(access::TAKE_FULL_ACCESS).with_input(access::FULL_ACCESS_TYPE),
        ],
    )
    .with_description(
        "change one of this native peer's settings, or give a peer full access or take it back; the peer applies it and rewrites its record",
    );
    ctx.register_handler(spec, body(Arc::downgrade(ctx), host))
        .await
        .map_err(|e| format!("host-settings handler: {e}"))
}

fn body(peer: Weak<PeerContext>, host: Weak<Backend>) -> HandlerBody {
    Arc::new(move |hctx: &HandlerContext| {
        let peer = peer.upgrade();
        let host = host.upgrade();
        let me = peer.as_ref().map(|p| p.peer_id().to_string()).unwrap_or_default();
        let path = require_single_resource_path(hctx.resource_target.as_ref(), &me, "app/host-settings (the record's path)");
        let giving = (hctx.operation == access::GIVE_FULL_ACCESS).then(|| FullAccess::from_entity(&hctx.params));
        let taking = (hctx.operation == access::TAKE_FULL_ACCESS).then(|| FullAccess::from_entity(&hctx.params));
        let setting = decode_params(&hctx.params);
        Box::pin(async move {
            let (Some(_peer), Some(host)) = (peer, host) else {
                return Ok(refuse(STATUS_INTERNAL_ERROR, "internal_error", "the native peer's host is gone"));
            };
            let path = match path {
                Ok(p) => p,
                Err(refused) => return Ok(refused),
            };
            if let Some(asked) = giving {
                return Ok(give(&host, &me, &path, asked).await);
            }
            if let Some(asked) = taking {
                return Ok(take(&host, &me, &path, asked).await);
            }
            if path != record_path(&me) {
                return Ok(refuse(STATUS_BAD_REQUEST, "invalid_path", "the resource must be this peer's host-settings record"));
            }
            let setting = match setting {
                Ok(s) => s,
                Err(why) => return Ok(refuse(STATUS_BAD_REQUEST, "invalid_params", &why)),
            };
            Ok(match host.apply_host_setting(&me, setting.clone()).await {
                Ok(outcome) => answer(&setting, outcome),
                Err(why) => refuse(STATUS_BAD_REQUEST, "not_applied", &why),
            })
        })
    })
}

/// `give-full-access`: the resource is the peer's marker, and the params name the same peer.
async fn give(host: &Backend, me: &str, path: &str, asked: Result<FullAccess, String>) -> HandlerResult {
    let asked = match asked {
        Ok(a) => a,
        Err(why) => return refuse(STATUS_BAD_REQUEST, "invalid_params", &why),
    };
    if path != access::full_access_path(me, &asked.peer) {
        return refuse(STATUS_BAD_REQUEST, "invalid_path", "the resource must be this peer's full-access marker for the peer named");
    }
    match host.give_full_access(me, &asked.peer).await {
        Ok(()) => match Entity::new("system/empty", to_ecf(&Value::Null)) {
            Ok(e) => HandlerResult::ok(e),
            Err(e) => refuse(STATUS_INTERNAL_ERROR, "internal_error", &e.to_string()),
        },
        Err(why) => refuse(STATUS_INTERNAL_ERROR, "not_applied", &why),
    }
}

/// `take-full-access`: as [`give`], the resource is the peer's marker and the params name the same
/// peer. Answered once B has removed the entry and revoked what it gave; taking back what was never
/// given is not an error.
async fn take(host: &Backend, me: &str, path: &str, asked: Result<FullAccess, String>) -> HandlerResult {
    let asked = match asked {
        Ok(a) => a,
        Err(why) => return refuse(STATUS_BAD_REQUEST, "invalid_params", &why),
    };
    if path != access::full_access_path(me, &asked.peer) {
        return refuse(STATUS_BAD_REQUEST, "invalid_path", "the resource must be this peer's full-access marker for the peer named");
    }
    match host.take_full_access(me, &asked.peer).await {
        Ok(_) => match Entity::new("system/empty", to_ecf(&Value::Null)) {
            Ok(e) => HandlerResult::ok(e),
            Err(e) => refuse(STATUS_INTERNAL_ERROR, "internal_error", &e.to_string()),
        },
        Err(why) => refuse(STATUS_INTERNAL_ERROR, "not_applied", &why),
    }
}

fn answer(setting: &Setting, outcome: Outcome) -> HandlerResult {
    let data = to_ecf(&Value::Map(vec![(text("setting"), text(setting.name())), (text("outcome"), text(outcome.as_str()))]));
    match Entity::new(ANSWER_TYPE, data) {
        Ok(result) => HandlerResult::ok(result),
        Err(e) => refuse(STATUS_INTERNAL_ERROR, "internal_error", &e.to_string()),
    }
}

fn refuse(status: u32, code: &str, message: &str) -> HandlerResult {
    HandlerResult::error(status, error_entity(code, message))
}
