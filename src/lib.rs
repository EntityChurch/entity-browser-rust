//! The app, as a library: the five parts and the two entry points the binaries call (plan `PLAN-2026-11-20-a`
//! P8). `src/main.rs` is a user of this crate, as the Book's ch. 7.3 has it, so a file under `tests/` can be one
//! too. Nothing depends on it as a library outside this repo; its Rust surface is OUT of the public surface
//! (`AGENTS.md` §The public surface).
//!
//! ⛔ **The parts stay private.** Dead-code analysis in a lib roots at what the lib exports, so `pub mod domain;`
//! here would stop rustc reporting any unused `pub` item under it, and the wasm32 floor below would go quiet. Export
//! an item by name, for the caller that needs it, never a part.

// The native binary is the CLI; `EntityApp` is only instantiated by the WASM frontend (browser / Tauri WebView).
// On native, the window and DOM modules compile as dead code, so silence those warnings.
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

/// The native binary's entry: the CLI is `shell::cli` (plan §3b Q4), its verbs, usage and log setup in one
/// file, because that is what a version promises.
#[cfg(not(target_arch = "wasm32"))]
pub fn cli_main() -> std::process::ExitCode {
    shell::cli::main()
}

/// The browser entry: `shell::app::start::start` is the boot (plan §3b Q4). `src/main.rs` holds the
/// `#[wasm_bindgen(start)]` export and calls this.
#[cfg(target_arch = "wasm32")]
pub async fn start() -> Result<(), wasm_bindgen::JsValue> {
    shell::app::start::start().await
}

/// The static publisher's write path and the registry emitter, by name, for `tests/common/mod.rs`: the published-root tests
/// (`published_root_walk`, `registry_static_resolve`) read the files these write, and the manifest and signature
/// through the [`DirFetcher`](domain::content_site::signed_root::DirFetcher) a `publish --verify` reads with, rather
/// than an in-memory restatement of the projection (plan `PLAN-2026-11-20-a` P8, the next slice).
#[cfg(not(target_arch = "wasm32"))]
pub use domain::content_site::{
    http_poll::crack_pointer,
    publish_writer::{write_entity, write_hash_pointer},
    registry_publish::{emit_registry, emit_registry_with_revocations, BindingSpec, DEFAULT_TTL_MS as REGISTRY_DEFAULT_TTL_MS},
    signed_root::{read_prior_head, DirFetcher, RootProjector, SignedRootReport},
};
