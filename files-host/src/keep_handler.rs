//! ⭐⭐ **`app/folder-sync:keep` — ask a peer to keep a folder, and the peer
//! writes its own record** (`DESIGN-2026-11-27-j` §7b Q-A, mechanism 2;
//! operator 11-27 (o): *"throw together a handler"*). ⚠ **PROVISIONAL**: a
//! prototype operation name, like `app/files`; nothing in arch's conventions
//! names it yet, and it goes back to arch once it has been run.
//!
//! ## Why a handler, not a tree write
//!
//! S4.3 had the asker `system/tree:put` a [`Kept`] record into the keeper's
//! tree. The operator's objection: one peer writing into another's tree to tell
//! it what to keep. Here the asker **calls** the keeper, and the keeper's own
//! body writes the record in its own tree. Same record, same loop after it
//! (`finish_keep`, `KeptSync`). What changes is who holds the pen.
//!
//! - **The kernel checks the grant before this body runs.** The resource is the
//!   record's path, `/{keeper}/app/entity-browser/kept-folders/{id}`. A grant
//!   for `keep` on `kept-folders/*` lets a caller ask, and nothing else. It gives
//!   no `system/tree` write anywhere.
//! - **A refusal comes back on the call**, typed: `400` for a bad ask, `409` for
//!   an id that already names another folder.
//! - **Asking twice is harmless.** If the folder is already kept here, under any
//!   id, the answer is that id and nothing is written.
//!
//! ⚠ **The body does not check that the owner shares the folder with this
//! peer.** It could not: that read needs a renew, and the loop already does
//! one. A keep the owner never allowed fails at the owner's end on the first
//! sync, and the status record says so.

use std::sync::{Arc, Weak};

use entity_ecf::{text, to_ecf, Value};
use entity_entity::Entity;
use entity_handler::{
    error_entity, require_single_resource_path, HandlerContext, HandlerResult, STATUS_BAD_REQUEST,
    STATUS_CONFLICT, STATUS_INTERNAL_ERROR,
};
use entity_sdk::register_handler::{HandlerBody, HandlerSpec, OperationSpec, RegisteredHandler};
use entity_sdk::PeerContext;

use crate::folder_sync::{kept_prefix, list_kept, Kept};
use crate::person_files;

/// Where the handler is bound: `/{keeper}/app/folder-sync`. ⚠ A prototype name.
pub const PATTERN: &str = "app/folder-sync";

/// The operation.
pub const KEEP: &str = "keep";

/// The request: `{from, folder}`, a [`Kept`] record's two fields.
const KEEP_TYPE: &str = "app/folder-sync/keep";

/// The answer: `{folder}`, the keeper's folder id for the kept copy.
const KEPT_ANSWER: &str = "app/folder-sync/kept";

/// `entity://{keeper}/app/folder-sync`.
pub fn handler_uri(keeper: &str) -> String {
    format!("entity://{keeper}/{PATTERN}")
}

/// `keep` params for `kept`.
pub fn keep_params(kept: &Kept) -> Result<Entity, String> {
    // ECF order: `from` < `folder` by length, then bytes.
    let data = to_ecf(&Value::Map(vec![
        (text("from"), text(kept.from.clone())),
        (text("folder"), text(kept.folder.clone())),
    ]));
    Entity::new(KEEP_TYPE, data).map_err(|e| format!("keep params: {e}"))
}

/// The keeper's folder id from a `keep` answer.
pub fn kept_answer(result: &Entity) -> Result<String, String> {
    let value = entity_browser_files_handler::body_of(result, KEPT_ANSWER)?;
    entity_browser_files_handler::field(&value, "folder")
        .and_then(Value::as_text)
        .map(str::to_string)
        .ok_or_else(|| "keep answer has no folder".to_string())
}

/// Register the handler on a peer's own context. **Hold the returned handle for
/// the peer's lifetime**: dropping it unregisters.
pub async fn install_on(ctx: &Arc<PeerContext>) -> Result<RegisteredHandler, String> {
    let spec = HandlerSpec::new(
        PATTERN,
        "folder-sync",
        vec![OperationSpec::new(KEEP).with_input(KEEP_TYPE).with_output(KEPT_ANSWER)],
    )
    .with_description("keep a copy of another peer's folder, synced: the keeper writes its own record");
    ctx.register_handler(spec, body(Arc::downgrade(ctx)))
        .await
        .map_err(|e| format!("folder-sync handler: {e}"))
}

/// The body. **Weak**, as `app/files`' is: a strong reference held by the peer's
/// own handler would keep the peer alive through itself.
fn body(peer: Weak<PeerContext>) -> HandlerBody {
    Arc::new(move |hctx: &HandlerContext| {
        let peer = peer.upgrade();
        let me = peer.as_ref().map(|p| p.peer_id().to_string()).unwrap_or_default();
        let path = require_single_resource_path(hctx.resource_target.as_ref(), &me, "app/folder-sync:keep (the keep record's path)");
        let params = decode_params(&hctx.params);
        Box::pin(async move {
            let Some(peer) = peer else {
                return Ok(refuse(STATUS_INTERNAL_ERROR, "internal_error", "the peer is gone"));
            };
            let path = match path {
                Ok(p) => p,
                Err(refused) => return Ok(refused),
            };
            let kept = match params {
                Ok(k) => k,
                Err(why) => return Ok(refuse(STATUS_BAD_REQUEST, "invalid_params", &why)),
            };
            Ok(keep(&peer, &path, kept).await)
        })
    })
}

/// Validate the ask, then write the record in this peer's own tree. The caller's
/// grant on `path` was checked before this ran.
async fn keep(peer: &Arc<PeerContext>, path: &str, kept: Kept) -> HandlerResult {
    let me = peer.peer_id().to_string();
    let Some(id) = path.strip_prefix(&kept_prefix(&me)).filter(|id| person_files::valid_folder_id(id)) else {
        return refuse(STATUS_BAD_REQUEST, "invalid_path", "the resource must be a keep record's path on this peer");
    };
    if kept.from == me {
        return refuse(STATUS_BAD_REQUEST, "invalid_params", "a peer does not keep its own folder");
    }
    let held = list_kept(&crate::port::DirectPeer::new(peer.clone()), &me);
    // Already kept, under whatever id: that id, and nothing written.
    if let Some((ours, _)) = held.iter().find(|(_, k)| *k == kept) {
        return answer(ours);
    }
    // ⛔ An id that already names another folder, or any other record (a stopped
    // keep, our own folder), is never overwritten by an ask.
    if held.iter().any(|(ours, _)| ours == id) || peer.store().read(path).entity().is_some() {
        return refuse(STATUS_CONFLICT, "occupied", "that folder id is already in use on this peer");
    }
    if peer.store().read(&person_files::folder_record_path(&me, id)).entity().is_some() {
        return refuse(STATUS_CONFLICT, "occupied", "that folder id is already one of this peer's folders");
    }
    let entity = match kept.to_entity() {
        Ok(e) => e,
        Err(e) => return refuse(STATUS_INTERNAL_ERROR, "internal_error", &e),
    };
    match peer.put(path.to_string(), entity).await {
        Ok(_) => answer(id),
        Err(e) => refuse(STATUS_INTERNAL_ERROR, "storage_error", &format!("the keep record was not written: {e}")),
    }
}

fn answer(folder: &str) -> HandlerResult {
    let data = to_ecf(&Value::Map(vec![(text("folder"), text(folder.to_string()))]));
    match Entity::new(KEPT_ANSWER, data) {
        Ok(result) => HandlerResult::ok(result),
        Err(e) => refuse(STATUS_INTERNAL_ERROR, "internal_error", &e.to_string()),
    }
}

fn refuse(status: u32, code: &str, message: &str) -> HandlerResult {
    HandlerResult::error(status, error_entity(code, message))
}

/// `{from, folder}`, as a [`Kept`] record decodes them: both required, and the
/// folder a valid id (F-8's rule).
fn decode_params(params: &Entity) -> Result<Kept, String> {
    if params.entity_type != KEEP_TYPE {
        return Err(format!("expected {KEEP_TYPE}, got {}", params.entity_type));
    }
    let as_record = Entity::new(crate::folder_sync::KEPT_TYPE, params.data.clone()).map_err(|e| e.to_string())?;
    Kept::from_entity(&as_record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_params_round_trip_and_a_half_ask_is_refused() {
        let kept = Kept { from: "A".into(), folder: person_files::mint_folder_id() };
        assert_eq!(decode_params(&keep_params(&kept).unwrap()).unwrap(), kept);
        let half = Entity::new(KEEP_TYPE, to_ecf(&Value::Map(vec![(text("from"), text("A"))]))).unwrap();
        assert!(decode_params(&half).is_err());
        let wrong = Entity::new("app/other", keep_params(&kept).unwrap().data).unwrap();
        assert!(decode_params(&wrong).is_err());
    }

    #[test]
    fn the_answer_names_the_folder() {
        let r = answer("abc");
        assert_eq!(kept_answer(&r.result).unwrap(), "abc");
    }
}
