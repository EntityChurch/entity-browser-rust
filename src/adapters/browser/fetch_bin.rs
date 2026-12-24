//! ⭐ **The page's byte source: the browser's `fetch`** — what the page's port hands a package
//! (`HostPeer::bytes`, `DESIGN-2026-12-08-j`). Moved from `domain::content_site::http_poll`, which
//! re-exports it, so the port (an adapter) does not reach up into the domain.
//!
//! Not on the boot path (`tools/net-lint.sh`'s allowlisted site): it runs behind a rendered surface or a
//! duty, after the frame loop is running, where a slow fetch is a slow panel and not a blank page.

#![cfg(target_arch = "wasm32")]

use std::future::Future;
use std::pin::Pin;

use entity_browser_host_port::fetch::{BinSource, Freshness, PollError};
use entity_browser_published_host::http::{admit_body, admit_declared};

/// The live [`BinSource`] — a browser `fetch()` of the URL. **Simple GET
/// only** (no custom request headers) so a static CDN answers without a
/// CORS preflight (the origin must still emit `Access-Control-Allow-Origin`
/// for a cross-origin fetch). Mutable tree nodes fetch `cache: no-store`;
/// immutable content blobs use the default cache (see `fetch_bytes`).
/// Wasm-only; native builds drive a fixture.
pub struct FetchBinSource;

impl BinSource for FetchBinSource {
    fn get(
        &self,
        url: String,
        freshness: Freshness,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, PollError>>>> {
        Box::pin(async move { fetch_bytes(&url, freshness).await })
    }
}

async fn fetch_bytes(url: &str, freshness: Freshness) -> Result<Vec<u8>, PollError> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let window = web_sys::window().ok_or_else(|| PollError::Unheard("no window".into()))?;
    // Cache policy follows the model (see `Freshness`): a MUTABLE tree node
    // (pointer / `.list`) lives at a STABLE URL whose content changes on a
    // republish, so the browser's default cache would serve a stale copy (the
    // "republished but shows old apps" symptom) → `no-store`, always fresh from
    // the network. An IMMUTABLE content blob is keyed by its own hash, so a
    // cached copy is always correct → leave it cacheable (content-addressing
    // already gives a changed entity a new URL). Offline still works either way
    // via the durable IDB / SW fallback (a failed fetch keeps the cached entity).
    // Still a header-free simple GET, so no CORS preflight.
    let opts = web_sys::RequestInit::new();
    if freshness == Freshness::Mutable {
        opts.set_cache(web_sys::RequestCache::NoStore);
    }
    let request = web_sys::Request::new_with_str_and_init(url, &opts)
        .map_err(|e| PollError::Decode(format!("request build failed: {e:?}")))?;
    let resp_val = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| PollError::Unheard(format!("fetch failed: {e:?}")))?;
    let resp: web_sys::Response =
        resp_val.dyn_into().map_err(|_| PollError::Decode("not a Response".into()))?;
    if !resp.ok() {
        let status = resp.status();
        // 404/410 is the origin *answering* that the entity is absent. Every
        // other non-ok status stays retryable — see `PollError::NotFound`.
        if status == 404 || status == 410 {
            return Err(PollError::NotFound(status));
        }
        return Err(PollError::Faulted(status));
    }
    let content_type = resp.headers().get("content-type").ok().flatten();
    // ⛔ `B-153` M14: the declared size before the body, and the real size
    // before the copy into wasm. (A streamed running total would need the
    // `ReadableStream` reader; the body sits in the JS heap until refused.)
    admit_declared(url, resp.headers().get("content-length").ok().flatten().as_deref())?;
    let buf_promise =
        resp.array_buffer().map_err(|e| PollError::Decode(format!("array_buffer: {e:?}")))?;
    // A body that fails while it is read was cut off: it did not arrive, so it
    // is *unheard*, never *unreadable* (DX §20-2, arch `-08-m` `A-08g-3`).
    let buf = JsFuture::from(buf_promise)
        .await
        .map_err(|e| PollError::Unheard(format!("the body was cut off: {e:?}")))?;
    let bytes = js_sys::Uint8Array::new(&buf);
    admit_body(url, bytes.length() as u64)?;
    let bytes = bytes.to_vec();
    // The host's own page for a file it does not hold: absent, as a 404 is.
    // Judged on the body — tauri labels every content address `text/html`.
    if crate::adapters::browser::net::is_page_fallback(url, content_type.as_deref(), &bytes) {
        return Err(PollError::NotFound(404));
    }
    tracing::debug!(url, "http_poll fetch ok");
    Ok(bytes)
}
