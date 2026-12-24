//! `same_pass_probe` — **no Direct write is readable in the pass that made
//! it, on IndexedDB, and each is readable once kept** (`B-178` step 5,
//! `?same_pass_probe`).
//!
//! ## Why this exists
//!
//! Step 5 moved the Direct arm's `DispatchHandle::put` / `put_over` / `remove`
//! from the pipeline's unscoped L0 writes onto the dispatched `PeerContext`
//! writes (`B-165`'s one road). A dispatch runs in a write scope
//! (`entity_store::scope`), and on IndexedDB a scoped write is hidden from
//! every other reader until IndexedDB has kept it: **kept before it is seen**.
//! Measured first, before the move (2026-11-20 (i)): the dispatched put was
//! pending at its first poll and a same-pass read answered absent, while the
//! L0 put and rewrite read back at once.
//!
//! This now pins the contract the move chose. A road that becomes readable in
//! the same pass again has gone back to visible-before-kept, which is the
//! `B-171` loss (a reload right after a change brings back the old value).
//!
//! **It needs a browser.** A native store commits inside the first poll, so
//! the native row below answers *visible* on every road.
//!
//! Each road writes its own path and is read back **synchronously, in the same
//! pass**, through `Peers::read_for_write` (the read every `B-178` site decides
//! on), then again once kept:
//!
//! | road | what |
//! |---|---|
//! | `put` | `DispatchHandle::put_detached`, fire-and-forget; read again until it lands |
//! | `rewrite` | `Peers::rewrite`; read again until it lands |
//! | `dispatched` | `PeerContext::put_cas(.., None)`, polled once, then read; then awaited and read again |
//!
//! ## The contract with the gate, which no compiler checks
//!
//! Published as a **JSON string** on `window.__ENTITY_SAME_PASS_PROBE__`, read
//! by `tests/e2e_worker.rs`
//! (`a_dispatched_write_on_indexeddb_is_read_back_only_once_it_is_kept`). Same
//! uncompiled two-file shape as `share_probe`: **grep both together.**


use entity_entity::Entity;

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::adapters::entity::peers::{Peers, Rewrite, WriteBase};
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// The prefix every road writes under.
pub fn probe_prefix(peer_id: &str) -> String {
    format!("/{peer_id}/app/entity-browser/same-pass-probe/")
}

/// A distinct entity per write, so no road reads another's bytes.
fn probe_entity(n: u64) -> Entity {
    let data = entity_ecf::to_ecf(&ciborium::Value::Map(vec![(
        ciborium::Value::Text("n".into()),
        ciborium::Value::Integer(n.into()),
    )]));
    Entity::new("app/entity-browser/same-pass-probe", data).expect("a small map encodes")
}

/// What a same-pass read of `path` found, against the hash just written:
/// `"written"`, `"absent"`, `"not_yet"`, or `"other"` (a different entity).
fn read_back(peers: &Peers, peer_id: &str, path: &str, wrote: &Entity) -> &'static str {
    match peers.read_for_write(peer_id, path) {
        WriteBase::Here(e) if e.content_hash == wrote.content_hash => "written",
        WriteBase::Here(_) => "other",
        WriteBase::Absent => "absent",
        WriteBase::NotYet => "not_yet",
    }
}

fn rewrite_label(r: Rewrite) -> &'static str {
    match r {
        Rewrite::Wrote => "wrote",
        Rewrite::Left => "left",
        Rewrite::NotYet => "not_yet",
        Rewrite::Sent => "sent",
        Rewrite::Refused => "refused",
    }
}

/// [`read_back`] until it finds the write, for up to 5 s: `"written"`, or
/// the last answer.
async fn landed(peers: &Peers, peer_id: &str, path: &str, wrote: &Entity) -> &'static str {
    let mut last = read_back(peers, peer_id, path, wrote);
    for _ in 0..50 {
        if last == "written" {
            break;
        }
        crate::adapters::entity::dispatch_handle::delay_ms(100).await;
        last = read_back(peers, peer_id, path, wrote);
    }
    last
}

/// Run every road on `peer_id` (Direct only) and say what each read back.
/// `seed` makes this run's entities distinct from any earlier run's.
pub async fn run(peers: &Peers, peer_id: &str, seed: u64) -> serde_json::Value {
    let mut report = serde_json::json!({ "peer_id": peer_id, "stage": "started" });
    let Some(DispatchHandle::Direct(ctx)) = peers.dispatch_handle(peer_id) else {
        report["stage"] = "not the direct arm".into();
        return report;
    };
    let Some(writer) = peers.dispatch_handle(peer_id) else {
        report["stage"] = "no writer".into();
        return report;
    };
    let prefix = probe_prefix(peer_id);

    // 1. The fire-and-forget put.
    let (put_path, put_e) = (format!("{prefix}put"), probe_entity(seed));
    writer.put_detached(put_path.clone(), put_e.clone());
    report["put_same_pass"] = read_back(peers, peer_id, &put_path, &put_e).into();

    // 2. The bound write, through the combinator the sites use.
    let (rw_path, rw_e) = (format!("{prefix}rewrite"), probe_entity(seed + 1));
    let wrote = rw_e.clone();
    let done = peers.rewrite(peer_id, rw_path.clone(), move |_| Some(wrote.clone()));
    report["rewrite"] = rewrite_label(done).into();
    report["rewrite_same_pass"] = read_back(peers, peer_id, &rw_path, &rw_e).into();

    // 3. Step 5's road: the dispatched CAS-create, polled once as `rewrite`
    //    polls its write, read in that pass, then awaited and read again.
    let (path, e) = (format!("{prefix}dispatched"), probe_entity(seed + 2));
    let mut fut = Box::pin(ctx.put_cas(path.clone(), e.clone(), None));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let first = std::future::Future::poll(fut.as_mut(), &mut cx);
    report["dispatched_first_poll"] = if first.is_ready() { "ready" } else { "pending" }.into();
    report["dispatched_same_pass"] = read_back(peers, peer_id, &path, &e).into();
    let answered = match first {
        std::task::Poll::Ready(r) => r,
        std::task::Poll::Pending => fut.await,
    };
    report["dispatched_answer"] = match answered {
        Ok(_) => "ok".to_string(),
        Err(e) => e.to_string(),
    }
    .into();
    report["dispatched_after_answer"] = read_back(peers, peer_id, &path, &e).into();

    // 1 and 2 once kept: each must land, or an `absent` above is a write that
    // was lost, not one that was not yet seen.
    report["put_landed"] = landed(peers, peer_id, &put_path, &put_e).await.into();
    report["rewrite_landed"] = landed(peers, peer_id, &rw_path, &rw_e).await.into();

    report["stage"] = "done".into();
    report
}

// ---------------------------------------------------------------------------
// The browser half
// ---------------------------------------------------------------------------

/// `?same_pass_probe=1`: run, and publish the report. One entry point, so the
/// shell reaches this part through one edge (`tools/part-map.py`).
#[cfg(target_arch = "wasm32")]
pub async fn run_if_requested(peers: &Peers, peer_id: &str) {
    if requested() {
        publish(&run(peers, peer_id, js_sys::Date::now() as u64).await);
    }
}

#[cfg(target_arch = "wasm32")]
fn requested() -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|s| s.contains("same_pass_probe=1"))
}

#[cfg(target_arch = "wasm32")]
fn publish(report: &serde_json::Value) {
    tracing::info!(%report, "B-178 same-pass probe");
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(
            &window,
            &wasm_bindgen::JsValue::from_str("__ENTITY_SAME_PASS_PROBE__"),
            &wasm_bindgen::JsValue::from_str(&report.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⚠ **Native answers *visible* on every road, which is the point of the
    /// browser row.** The memory store commits inside the first poll, so a
    /// native row cannot tell kept-before-seen from visible-before-kept. This
    /// pins the probe's own plumbing (each road wrote, each read reaches the
    /// tree) so a browser `absent` is the store's answer, not the probe's.
    #[tokio::test]
    async fn every_road_reads_back_in_the_same_pass_on_a_native_store() {
        let peers = Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let r = run(&peers, &pid, 1).await;
        println!("B-178 same-pass probe (native): {r}");
        assert_eq!(r["stage"], "done", "{r}");
        assert_eq!(r["put_same_pass"], "written", "{r}");
        assert_eq!(r["rewrite"], "wrote", "{r}");
        assert_eq!(r["rewrite_same_pass"], "written", "{r}");
        assert_eq!(r["dispatched_answer"], "ok", "{r}");
        assert_eq!(r["dispatched_same_pass"], "written", "{r}");
        assert_eq!(r["put_landed"], "written", "{r}");
        assert_eq!(r["rewrite_landed"], "written", "{r}");
        assert_eq!(r["dispatched_after_answer"], "written", "{r}");
    }
}
