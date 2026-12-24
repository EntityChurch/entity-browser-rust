//! `ops::download` — materialize a pulled file onto the local device.
//!
//! A `host/filesystem:read` returns the file entity plus an `included` map
//! carrying the content blob and (for small files) its chunks
//! (DOMAIN-LOCAL-FILES §4.1 / build_included). This module reassembles the
//! bytes from that map and hands them to the browser as a download — the
//! "get it onto the phone" step. WASM-only: the browser download API and
//! `EntityApp` are both wasm.
//!
//! Slice-0 scope: works when the response is self-contained (blob + all
//! chunks inline, i.e. small files). Larger files whose chunks are NOT
//! inlined surface a loud "chunk missing" error rather than a silent
//! partial write — the follow-up is to fetch the missing chunks via a
//! `system/content:get` round-trip against the same peer.

#![cfg(target_arch = "wasm32")]

use entity_handler::HandlerResult;
use entity_store::MemoryContentStore;

use crate::adapters::storage::blob;

/// Reassemble the file bytes from a `host/filesystem:read` result, without saving
/// them anywhere: the caller downloads them ([`save_bytes`]) or keeps them in My
/// files.
pub fn materialize(result: &HandlerResult) -> Result<Vec<u8>, String> {
    // Rebuild a content store from the response's included entities so the
    // shared reassembler can resolve the blob → chunks. Keyed by content
    // hash, matching the `included` map keys.
    let store = MemoryContentStore::new();
    // Only bodies that re-hash to their key (`B-337`): one that does not stays
    // unresolved, which reassemble() reports loudly below.
    entity_sdk_files::file_offer::keep_included(&store, &result.included);
    let held = |h: &entity_hash::Hash| blob::held_now(&store, h);

    // Identify the blob: it's the one included entity that reads as a blob
    // manifest, in either shape (`B-373`: one stored before CONTENT v3.9 has no
    // `sizes`, and the kernel's decode refused it here). Chunks are not blobs.
    let blob_hash = result
        .included
        .keys()
        .find(|h| held(h).is_some_and(|e| blob::layout(&e).is_ok()))
        .copied()
        .ok_or_else(|| "no content blob in read response".to_string())?;

    blob::reassemble_blob(blob_hash, held).map_err(|e| {
        format!(
            "reassemble failed ({e:?}) — the file's chunks may not be inlined \
             (large-file transfer is a follow-up)"
        )
    })
}

/// Hand already-reassembled `bytes` to the browser as a download. The public
/// entry point for a pull that did its own reassembly — a `system/content`
/// closure walk (`file_offer::pull_offer`) returns bytes, not a `HandlerResult`,
/// so it needs the save half without the `host/filesystem` half.
pub fn save_bytes(filename: &str, bytes: &[u8]) -> Result<(), String> {
    let mut parts = Parts::new();
    parts.push(bytes);
    parts.save(filename)
}

/// ⭐ A download assembled from parts as they arrive (`B-153` P3b-2): each part
/// is copied out of wasm memory when it is pushed, so a file saved through this
/// is never whole in wasm. The browser joins the parts into one `Blob`.
pub struct Parts {
    array: js_sys::Array,
}

impl Parts {
    pub fn new() -> Self {
        Parts { array: js_sys::Array::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.array.push(&js_sys::Uint8Array::from(bytes));
    }

    /// Start the download named `filename`.
    pub fn save(self, filename: &str) -> Result<(), String> {
        trigger_browser_download(filename, &self.array)
    }
}

impl Default for Parts {
    fn default() -> Self {
        Self::new()
    }
}

/// Hand `parts` to the browser as a download named `filename`, using an
/// object-URL + a synthetic anchor click. Revokes the URL after.
fn trigger_browser_download(filename: &str, array: &js_sys::Array) -> Result<(), String> {
    use wasm_bindgen::JsCast;

    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;

    // Blob from a [Uint8Array] sequence (no BlobPropertyBag needed — the
    // download attribute carries the filename/extension).
    let blob = web_sys::Blob::new_with_u8_array_sequence(array)
        .map_err(|e| format!("blob create failed: {e:?}"))?;

    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|e| format!("object url failed: {e:?}"))?;

    let anchor = document
        .create_element("a")
        .map_err(|e| format!("create anchor failed: {e:?}"))?;
    anchor.set_attribute("href", &url).ok();
    anchor.set_attribute("download", filename).ok();
    anchor.set_attribute("hidden", "").ok();
    let el: web_sys::HtmlElement = anchor
        .dyn_into()
        .map_err(|_| "anchor is not an HtmlElement".to_string())?;
    // In the document while clicked, which every browser starts a download from.
    let body = document.body().ok_or("no document body")?;
    body.append_child(&el).ok();
    el.click();
    el.remove();

    // ⛔ Not revoked at once: the click only ASKS for the download, and the browser reads the blob
    // after this returns — Firefox from its download manager, on its own schedule — so a URL
    // revoked here can be gone before a large file is read (12-17: a 123 MB build output saved
    // oddly). Freed a minute later, by a one-shot callback that frees itself (no `forget`).
    let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
        web_sys::Url::revoke_object_url(&url).ok();
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), REVOKE_AFTER_MS);
    Ok(())
}

/// How long a download's object URL outlives the click that asked for it.
const REVOKE_AFTER_MS: i32 = 60_000;
