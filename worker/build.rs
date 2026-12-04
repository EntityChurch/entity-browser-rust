// The Worker links with the app's WASM memory limits, from the one place they are owned.
#[path = "../build-support/wasm_memory.rs"]
mod wasm_memory;

fn main() {
    println!("cargo:rerun-if-changed=../build-support/wasm_memory.rs");
    // The Worker embeds no Knowledge Base, so its floor is the bare one.
    wasm_memory::emit_wasm_memory_limits(0);
}
