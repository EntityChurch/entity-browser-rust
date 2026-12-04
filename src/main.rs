//! The `entity-browser` binary: a user of the library (`src/lib.rs`), which holds every module. Native, it is
//! the CLI; on wasm32 it is the browser entry. There is no native UI: the active browser path is `make wasm` /
//! `make serve` and the active desktop path is Tauri (`make tauri-run`), both of which run the WASM frontend.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    entity_browser_rust::cli_main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // wasm_bindgen entry handles everything
}

/// The `#[wasm_bindgen(start)]` export stays in the binary, where it always was: the worker bin links none of
/// the library, and this keeps the start export in the one bundle that boots the app.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn start() -> Result<(), wasm_bindgen::JsValue> {
    entity_browser_rust::start().await
}
