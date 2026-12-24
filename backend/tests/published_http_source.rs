//! **B reads a published tree over HTTP** — `published-host::native::HttpBinSource`, the page's
//! `FetchBinSource` rule for rule (B-324 slice 4b, `DESIGN-2026-12-07-g` §13).
//!
//! A real TCP server serves one entity the way a static publisher does (the hashable body at its
//! content address, a `system/hash` pointer at its tree path). Hop 1 and hop 2 go through the native
//! source and the same hash gate the page uses; a missing file is *not found*; an origin that answers
//! every path with its HTML page (an SPA fallback) is *not found* too, never a body to decode.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use entity_browser_published_host::http::{content_url, fetch_content, fetch_pointer, BinSource, Freshness, PollError, HASH_POINTER_TYPE};
use entity_browser_published_host::native::HttpBinSource;
use entity_entity::Entity;

/// Serve `files` (path → (content type, body)) until the test ends. Returns the origin.
fn serve(files: HashMap<String, (&'static str, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let files = files.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, ctype, body) = match files.get(&path) {
                    Some((ctype, body)) => ("200 OK", *ctype, body.clone()),
                    None => ("404 Not Found", "text/plain", b"not found".to_vec()),
                };
                let head = format!("HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    origin
}

fn path_of(url: &str, origin: &str) -> String {
    url.strip_prefix(origin).expect("under the origin").to_string()
}

#[tokio::test(flavor = "current_thread")]
async fn b_fetches_a_published_entity_by_both_hops_and_refuses_what_is_not_there() {
    let entity = Entity::new("app/feed/entry", entity_ecf::to_ecf(&entity_ecf::Value::Text("a post".into()))).expect("entity");
    let h = entity.content_hash;
    let body = entity_ecf::ecf_for_hash(&entity.entity_type, &entity.data);
    let pointer = entity_ecf::ecf_for_hash_value(HASH_POINTER_TYPE, &entity_ecf::Value::Bytes(h.to_bytes()));
    // The content address is a path under any origin; build it under a placeholder one.
    let content_path = path_of(&content_url("http://o", &h), "http://o");
    let mut files = HashMap::new();
    files.insert(content_path, ("application/octet-stream", body));
    files.insert("/peer/app/feed/index.bin".to_string(), ("application/octet-stream", pointer));
    files.insert("/spa/app/feed/index.bin".to_string(), ("text/html; charset=utf-8", b"<!doctype html><html></html>".to_vec()));
    let origin = serve(files);
    let src = HttpBinSource::new().expect("client");

    let got = fetch_pointer(&src, &format!("{origin}/peer/app/feed/index.bin")).await.expect("hop 1");
    assert_eq!(got, h, "the pointer names the published entity");
    let fetched = fetch_content(&src, &origin, &got).await.expect("hop 2, through the hash gate");
    assert_eq!(fetched.content_hash, h);

    let missing = src.get(format!("{origin}/peer/app/feed/nothing.bin"), Freshness::Mutable).await;
    assert!(matches!(missing, Err(PollError::NotFound(404))), "a missing file is not found: {missing:?}");

    let spa = src.get(format!("{origin}/spa/app/feed/index.bin"), Freshness::Mutable).await;
    assert!(matches!(spa, Err(PollError::NotFound(404))), "an HTML page at a data path is not found, never decoded: {spa:?}");
}
