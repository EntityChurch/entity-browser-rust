//! Embeds the app's files — `../dist`, what `make wasm-release` writes and the window's `frontendDist`
//! names — so the binary serves the build it was made with, as the window does (`B-130`: a desktop
//! serving a six-day-old build from another process was the failure that made that a refusal).
//!
//! A tree with no `dist/` (a fresh clone, a gate that never built the wasm) compiles to a binary that
//! holds no app and **refuses to run** saying so (`main.rs`). Building it is not refused, because
//! `make test` and `make lint` compile every member and must not need the wasm first.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else if let Ok(rel) = p.strip_prefix(base) {
            let key = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
            out.push((key, p.canonicalize().unwrap_or(p)));
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = manifest.join("../dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut files = Vec::new();
    walk(&dist, &dist, &mut files);
    files.sort();
    let mut src = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for (key, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(src, "    ({key:?}, include_bytes!({:?})),", path.display().to_string()).unwrap();
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("assets.rs");
    std::fs::write(out, src).unwrap();
    if files.is_empty() {
        println!("cargo:warning=entity-browser-node: no ../dist, so this binary holds no app and will refuse to run (`make node` builds it with one)");
    }
}
