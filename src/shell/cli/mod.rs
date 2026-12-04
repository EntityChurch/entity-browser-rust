//! **The native CLI — this repo's declared public surface** (`AGENTS.md` §*The public surface*; plan §3b Q4).
//! Its verbs, their flags and exit codes, and the usage text are here and nowhere else: `publish`
//! (`domain::content_site::publish`), `registry` (`domain::content_site::registry_publish`) and `builds`
//! (`build_slots`, below). `main.rs`'s native `main` calls [`main`]. Native-only: nothing in the WASM app
//! reads it.

// C9 — retained shells + /builds.json, the publisher half of rollback (row 10).
// The `builds` verb of the native CLI; nothing in the WASM app reads it.
pub mod build_slots;

/// Install the native binary's log subscriber. See the call site in [`main`]
/// for why this did not exist and what it cost.
///
/// **Idempotent and never fatal.** `try_init` fails only if something already
/// installed a global subscriber, which on this path means a test harness; a
/// publish must not abort because logging was already configured.
fn native_logging_init() {
    use tracing_subscriber::{fmt, EnvFilter};
    // Not `RUST_LOG`: this binary runs inside a container whose environment the
    // Makefile owns, and `RUST_LOG` is routinely set for cargo's own benefit.
    let filter = EnvFilter::try_from_env("ENTITY_LOG")
        .unwrap_or_else(|_| EnvFilter::new("warn"));
    // stderr, so a warning never lands inside output a caller is parsing —
    // `publish`'s stdout report is read by `make` targets and by `--verify`.
    let _ = fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .without_time()
        .try_init();
}

/// The native binary: dispatch a verb, or print what there is.
pub fn main() -> std::process::ExitCode {
    // There is no native UI, but the native binary IS the headless home for
    // the publish pipeline ([C] — `entity-browser publish [OUT_DIR]`), which
    // needs no browser. Dispatch the verb; bare invocation keeps the
    // deprecation redirect.
    // ⛔⛔ **BEFORE ANY VERB, because without this every `tracing::warn!` on the
    // publish path goes nowhere — and did, for as long as those warnings have
    // existed** (`B-55`, measured 2026-11-02). The wasm app and the worker
    // install `tracing-wasm`; `src-tauri` carries `tracing-subscriber`. This
    // binary, whose entire audience is a publisher at a desk who can still fix
    // what it reports, installed nothing at all — so `crate::domain::apps::ingest`'s warning
    // that *"this bundle names outside hosts and declares no `reach`, so the
    // host will DENY all of them"* was written, correct, and unreachable while
    // five apps shipped with no network.
    //
    // ⚠ **A warning nobody can see is not a weaker enforcement point, it is
    // zero.** It reads in a diff exactly like one that works, which is why this
    // went unnoticed through the session that wrote the warning AND the session
    // that debugged the thing it warns about.
    //
    // Default `warn`: a publish is a human-facing command whose normal output
    // is its own report, so `info` would bury the thing this exists to surface.
    // `ENTITY_LOG` overrides (`ENTITY_LOG=debug`, `ENTITY_LOG=entity_browser=trace`).
    native_logging_init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("publish") {
        return crate::domain::content_site::publish::run(&args);
    }
    // B16 — the naming half. A registry is a static publisher like any other
    // (EXTENSION-REGISTRY §7.4), so it gets its own verb rather than a flag on
    // `publish`: it emits a different subgraph under a DIFFERENT identity, and
    // conflating the two would let one invocation sign both a content tree and
    // the names that point at it.
    if args.first().map(String::as_str) == Some("registry") {
        return crate::domain::content_site::registry_publish::run(&args);
    }
    // C9 — retain this tree's shell as a rollback target and record it in
    // /builds.json. A separate verb because it acts on an ASSEMBLED tree and is
    // the last step, after both halves of `site-dist` have written it.
    if args.first().map(String::as_str) == Some("builds") {
        return build_slots::run(&args);
    }

    eprintln!("entity-browser: there is no native UI build.");
    eprintln!();
    eprintln!("Native commands:");
    eprintln!("  entity-browser publish [OUT_DIR]  — render the site set to static HTML (make site)");
    eprintln!("      [--ingest=<dir>]              — source sites from a content-team render/ emit (disk→tree)");
    eprintln!("      [--published-at=<unix-ms>]    — pin the signed root's `published_at` so the publish is");
    eprintln!("                                      byte-reproducible (committed corpora). §3.3a reads it as");
    eprintln!("                                      \"no earlier than T\": a PAST instant only. Omit for the clock");
    eprintln!("  entity-browser registry OUT_DIR --bind=NAME=PEER_ID@ORIGIN [--bind=...]");
    eprintln!("                                    — emit a static name registry (signed bindings + signed root)");
    eprintln!("      @ORIGIN is REQUIRED           — arch D10: a binding with no transports resolves to a");
    eprintln!("                                      peer-id the consumer has no way to reach");
    eprintln!("      [--revoke=BINDING_HASH]       — revoke a binding an earlier run into OUT_DIR printed;");
    eprintln!("                                      repeatable, and kept by later runs until it expires");
    eprintln!("      [--ttl-days=N]                — binding lifetime (default 30; a null ttl is not expressible)");
    eprintln!("      [--identity-seed=HEX]         — 32-byte hex; omit to use the durable registry identity");
    eprintln!("      flags take `=`                — `--bind NAME=…` with a space is NOT this flag");
    eprintln!("  entity-browser builds OUT_DIR [--notes=…] [--released-at=…] [--keep=N] [--prune]");
    eprintln!("                                    — retain this tree's shell at /builds/<id>/ and record");
    eprintln!("                                      it in /builds.json, so a bad build has somewhere to");
    eprintln!("                                      fall back TO (row 10 / C9). Run it LAST.");
    eprintln!("      [--min-rollback-index=N]      — advance the anti-rollback floor. Monotone; only for a");
    eprintln!("                                      build that fixes something not safely rollback-able");
    eprintln!("      --prune                       — remove retained shells beyond --keep. NEVER removes an");
    eprintln!("                                      asset a surviving shell names");
    eprintln!("  entity-browser registry OUT_DIR --verify");
    eprintln!("                                    — prove an emitted registry: pointers, signature, walkable closure");
    eprintln!("                                      (use THIS, not `publish --verify` — different durable identity)");
    eprintln!();
    eprintln!("Active build targets:");
    eprintln!("  make wasm       — browser build (DOM)");
    eprintln!("  make tauri-run  — desktop build (DOM in WebView + System backend peer)");
    std::process::ExitCode::FAILURE
}
