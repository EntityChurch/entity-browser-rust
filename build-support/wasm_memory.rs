//! Included by `build.rs` and `worker/build.rs` with `#[path]`; build-script code, never linked into a binary.

use std::env;

/// The WASM linear-memory limits, owned here and nowhere else (`B-153`, plan
/// `PLAN-2026-11-15-a` §P0.1–2). `.cargo/config.toml` keeps only the stack flags.
///
/// Both wasm binaries link with these: the app (`build.rs`) and the Worker (`worker/build.rs`), which holds the
/// peer and its store and so needs the ceiling as much as the app does. A `cargo:rustc-link-arg` reaches every
/// binary of the package that prints it and no other, so when the Worker became its own package (plan P8) it
/// would have linked at the linker's defaults. The Worker passes `0` for the KB: it embeds none.
///
/// - **Floor (`--initial-memory`): 16 MiB plus whatever the KB embeds.** It used to
///   be a flat 96 MiB, sized for a 52 MiB corpus that default builds no longer
///   embed, so every tab reserved ~80 MiB it never used. A KB build still needs
///   the room just to link (lld: *"initial memory too small"*), so the floor
///   follows the embed rather than being one number for both.
/// - **Ceiling (`--max-memory`): 2 GiB.** A reservation, not an allocation. At
///   512 MiB a 40 × 10 MiB upload trapped on `rust_oom` at file 22 and killed the
///   instance. 2 GiB stays below the sign bit of a 32-bit pointer.
///
/// The ceiling is also handed to the program (`ENTITY_WASM_MAX_MEMORY`), because
/// headroom is *ceiling minus what is grown*, and a second copy of the number in
/// Rust would drift from this one.
pub fn emit_wasm_memory_limits(kb_embedded_bytes: usize) {
    const PAGE: usize = 64 * 1024;
    const FLOOR: usize = 16 * 1024 * 1024;
    const CEILING: usize = 2 * 1024 * 1024 * 1024;
    let initial = (FLOOR + kb_embedded_bytes).div_ceil(PAGE) * PAGE;
    println!("cargo:rustc-env=ENTITY_WASM_MAX_MEMORY={CEILING}");
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo:rustc-link-arg=--initial-memory={initial}");
        println!("cargo:rustc-link-arg=--max-memory={CEILING}");
        println!(
            "cargo:warning=wasm memory: floor {:.1} MiB, ceiling {} MiB",
            initial as f64 / (1024.0 * 1024.0),
            CEILING / (1024 * 1024)
        );
    }
}
