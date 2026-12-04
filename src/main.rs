// The native binary is a deprecation stub — `EntityApp` is only
// instantiated by the WASM frontend (browser / Tauri WebView). On
// native, every module compiles as dead code, so silence those
// warnings.
#![cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, unused_imports)
)]
// ⛔ The floor (plan P3, 2026-11-22): every browser build — release, `demo-apps`, the e2e `demo-apps,probes` —
// was brought to zero dead-code and unused-import warnings, item by item, so a new one is an ERROR there, not a
// warning nobody reads. Gate an item to the builds that use it (`cfg(not(target_arch = "wasm32"))`, `cfg(test)`,
// `cfg(feature = …)`) or give it an item-level allow with its reason; never a file-wide one.
#![cfg_attr(target_arch = "wasm32", deny(dead_code, unused_imports))]

// The five parts, lowest first (`tools/part-map.py --check`: a module may use its own part or a lower
// one; probes are used by none). Code names an item through its part, `crate::adapters::entity::peers::Peers`,
// so a `use` line says which way its edge goes. The two `use`s below are the only shims, and they stay:
// `i18n` and `app_paths` are vocabulary, where the part adds nothing (`PLAN-2026-11-20-a` §3b Q4).

// ── base: the vocabulary below every part: uses nothing of ours
mod base;
pub(crate) use base::app_paths;
pub(crate) use base::i18n;

// ── adapters: our code over the substrates (the SDK, the browser, Tauri); uses base
mod adapters;

// ── domain: the product's rules (feed, files, sharing, sites, apps); uses adapters and base
mod domain;

// ── shell: windows, DOM and the app; uses any part below
mod shell;

// ── probes: test and measurement only; used by no part
mod probes;

// Native binary — prints a deprecation message and exits. There is no
// native UI: the active browser path is `make wasm` / `make serve` and
// the active desktop path is Tauri (`make tauri-run`), both of which
// run the WASM frontend. (The legacy native renderer was removed.)
#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    // The native binary is the CLI, and the CLI is `shell::cli` (plan §3b Q4): its verbs, usage and log
    // setup in one file, because that is what a version promises.
    shell::cli::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // wasm_bindgen entry handles everything
}

/// The browser entry: `shell::app::start::start` is the boot (plan §3b Q4). This wrapper keeps the
/// `#[wasm_bindgen(start)]` export where it always was.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn start() -> Result<(), wasm_bindgen::JsValue> {
    shell::app::start::start().await
}
