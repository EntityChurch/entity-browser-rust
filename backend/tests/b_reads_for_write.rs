//! ⭐ **B's port answers what a write may build on from its own store** (`B-345` phase 2,
//! `HostPeer::read_for_write`). A record nobody wrote is *absent*, so a default is the right write; the
//! record once written is *here*, the bytes that were written. Every `rewrite` a module makes over B's
//! port starts from this answer.

use std::sync::Arc;

use entity_entity::Entity;
use entity_sdk::{PeerContext, PeerContextBuilder};
use entity_sdk_dispatch::dispatch_handle::DispatchHandle;
use entity_sdk_port::port::{DirectPeer, HostPeer, WriteBase};

fn peer() -> Arc<PeerContext> {
    let ctx = Arc::new(
        PeerContextBuilder::new()
            .keypair(entity_crypto::Keypair::from_seed([7; 32]))
            .build()
            .expect("the peer builds"),
    );
    ctx.start_engines();
    ctx
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b_reads_absent_then_what_was_written() {
    let ctx = peer();
    let port = DirectPeer::new(ctx.clone());
    let path = format!("/{}/app/b345/setting", port.peer_id());

    assert!(
        matches!(port.read_for_write(&path), WriteBase::Absent),
        "nothing was written, so a default is the right write"
    );

    let written = Entity::new("app/b345/setting", entity_ecf::to_ecf(&entity_ecf::Value::Text("on".into())))
        .expect("encodes");
    DispatchHandle::Direct(ctx.clone()).put(path.clone(), written.clone()).await.expect("the write lands");

    match port.read_for_write(&path) {
        WriteBase::Here(e) => assert_eq!(e.content_hash, written.content_hash, "the bytes that were written"),
        other => panic!("a written record must be here to build on, got {other:?}"),
    }
}
