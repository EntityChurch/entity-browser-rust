//! `entity-browser-node` — **B as a program of its own: no window, no tray, no graphics** (`B-398`).
//!
//! `backend/` is a library: it calls `tokio::spawn` without creating a runtime and has no process or
//! signal handling of its own (`MODEL-NATIVE-HOST-RUNTIME` §0). This file supplies those three, and
//! runs what `src-tauri`'s `setup` runs for B — the same calls in the same order — without the window.
//! ⛔ **A statement here that is not process, runtime, signal or refusal plumbing belongs in `backend/`**,
//! where the window reaches it too.
//!
//! What a person gets: the native peer on its fixed port, and the app server on its own, serving the
//! app this binary was built with (`build.rs`), so any browser on the machine or the LAN is its window.
//!
//! Exit codes: `0` a clean stop on SIGTERM/SIGINT · `1` a refusal to run (`B-130`) or a stop that left
//! a door open (`Backend::shutdown`). ⛔ There is no instance guard beyond the ports: a second copy, or a
//! desktop already running, fails the preflight and says which port.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use entity_browser_backend::{app_server, backend_log, builds, domain_build, host, persistence, Backend, Fatal};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

/// As the window's `SHUTDOWN_BOUND`: a silent router must not hold the exit.
const SHUTDOWN_BOUND: Duration = Duration::from_secs(5);

/// The app's files, embedded. Exact paths only: an absent path is `None`, never `index.html` (`B-231`).
struct EmbeddedAssets;

impl app_server::Assets for EmbeddedAssets {
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
        let (_, bytes) = embedded::ASSETS.iter().find(|(k, _)| *k == path)?;
        Some((bytes.to_vec(), mime_for(path).to_string()))
    }
}

/// The types `dist/` holds. `application/wasm` is the one that matters: a browser compiles a module
/// as it streams only when the server says so.
fn mime_for(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("json") => "application/json",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("webmanifest") => "application/manifest+json",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The `log` facade's records, to stderr. `backend_log::init_tracing` takes `tracing` (and the window's
/// log stream); `log` needs its own logger, which the window gets from `tauri-plugin-log`.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{:<5} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

static LOGGER: StderrLog = StderrLog;

/// `B-130`: a node that cannot serve what it says it serves refuses to run, on stderr, with exit 1.
fn refuse(fatal: &Fatal) -> ExitCode {
    log::error!("{}", fatal.message);
    eprintln!("\n!! entity-browser-node: refusing to run. {}\n", fatal.message);
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let _ = log::set_logger(&LOGGER).map(|()| log::set_max_level(log::LevelFilter::Info));
    backend_log::init_tracing();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("build") {
        return build(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("tree") {
        return tree(&args[1..]);
    }
    // ⛔ Any other word is refused, never ignored: with no verb this binary IS B, on the shared peer store,
    // and `entity-browser-node --help` once started it there (12-23 (h)).
    if let Some(word) = args.first() {
        eprintln!(
            "entity-browser-node: unknown `{word}`. With no arguments it runs B; `build …` builds a published \
             repository headless (`make domain-build`); `tree <dir> [--paths=a,b]` prints a directory's bundle name."
        );
        return ExitCode::from(2);
    }

    if embedded::ASSETS.is_empty() {
        return refuse(&Fatal {
            message: "this binary was built without the app (no dist/ at build time); build it with `make node`"
                .into(),
        });
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => return refuse(&Fatal { message: format!("cannot start an async runtime: {e}") }),
    };
    runtime.block_on(run())
}

async fn run() -> ExitCode {
    log::info!("entity-browser-node {} starting", env!("CARGO_PKG_VERSION"));
    // ⛔ `B-460`: before anything is read or started, an older desktop refuses data a newer one saved.
    if let Err(fatal) = persistence::check_data_format() {
        return refuse(&fatal);
    }
    let backend = Backend::load();

    let unmanaged = persistence::count_unmanaged_identities();
    if unmanaged > 0 {
        log::info!(
            "{unmanaged} identit{} in the shared peer store are not managed by Tori and were not adopted",
            if unmanaged == 1 { "y" } else { "ies" },
        );
    }

    // The window's order: both fixed ports checked before anything binds, then the app server for a
    // returning install, then B, then the app server again for a first launch (`ensure_spa_server`).
    if let Err(message) = host::preflight_peer_port() {
        return refuse(&Fatal { message });
    }
    let assets: Arc<dyn app_server::Assets> = Arc::new(EmbeddedAssets);
    if let Err(fatal) = backend.ensure_spa_server(assets.clone()) {
        return refuse(&fatal);
    }
    backend.start_at_launch().await;
    if let Err(fatal) = backend.ensure_spa_server(assets) {
        let _ = backend.shutdown(SHUTDOWN_BOUND).await;
        return refuse(&fatal);
    }
    match backend.app_server_port() {
        Some(port) => log::info!("open http://localhost:{port}/ in a browser: that is this peer's window"),
        None => log::info!("no app server is running (no peer here serves the app)"),
    }

    let signal = wait_for_stop().await;
    log::info!("{signal}: stopping the backend, then exiting");
    if backend.shutdown(SHUTDOWN_BOUND).await {
        ExitCode::SUCCESS
    } else {
        // As the window: a stop that left a door open is not a clean one.
        ExitCode::from(1)
    }
}

/// ⭐ **`build`: the domain's peer builds the code host's published version and exits** (`B-407`;
/// `entity_browser_backend::domain_build`). No port is opened. Exit `0` the build ended, `1` it failed
/// or was refused before it started, `2` the words were wrong. SIGINT/SIGTERM stop the wait, not the
/// build's runs: a run in progress is the supervisor's, and a restart fails the walk and reuses each
/// step that succeeded.
fn build(args: &[String]) -> ExitCode {
    let ask = match domain_build::Ask::parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("entity-browser-node build: {e}\nusage: {}", domain_build::USAGE);
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => return refuse(&Fatal { message: format!("cannot start an async runtime: {e}") }),
    };
    let say = |line: &str| eprintln!("build: {line}");
    let ended = runtime.block_on(async {
        tokio::select! {
            r = domain_build::run(&ask, &say) => Some(r),
            s = wait_for_stop() => { eprintln!("build: {s}: stopped waiting"); None }
        }
    });
    match ended {
        Some(Ok(s)) if s.state == domain_build::State::Ended => {
            eprintln!("build: ended — {} step(s); its record is {}", s.steps.len(), s.id);
            ExitCode::SUCCESS
        }
        Some(Ok(s)) => {
            eprintln!("build: FAILED — {}", s.why.as_deref().unwrap_or("no reason recorded"));
            ExitCode::from(1)
        }
        Some(Err(e)) => {
            eprintln!("build: refused — {e}");
            ExitCode::from(1)
        }
        None => ExitCode::from(1),
    }
}

/// ⭐ **`tree <dir> [--paths=a,b] [--scratch=<dir>]`: the bundle name a build input over those paths of
/// `dir` is handed** (BUILD-FILE §3, `B-480`), as B versions `dir`: the value a build file's `tree` pin
/// writes. Prints the hex on stdout. Exit `0`, `1` it could not be read, `2` the words were wrong.
fn tree(args: &[String]) -> ExitCode {
    const USAGE: &str = "entity-browser-node tree <dir> [--paths=a,b] [--scratch=<dir>]";
    let (mut dir, mut paths, mut scratch) = (None, None, None);
    for a in args {
        match a.split_once('=') {
            Some(("--paths", v)) => paths = Some(v.split(',').map(|p| p.trim_end_matches('/').to_string()).collect::<Vec<_>>()),
            Some(("--scratch", v)) => scratch = Some(std::path::PathBuf::from(v)),
            None if dir.is_none() && !a.starts_with("--") => dir = Some(std::path::PathBuf::from(a)),
            _ => {
                eprintln!("entity-browser-node tree: `{a}` is not a word of tree\nusage: {USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("entity-browser-node tree: which directory?\nusage: {USAGE}");
        return ExitCode::from(2);
    };
    let Some(scratch) = scratch.or_else(|| {
        std::env::var_os("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))
            .map(|c| c.join("entity-browser-node"))
    }) else {
        eprintln!("entity-browser-node tree: no cache directory (XDG_CACHE_HOME, HOME): give --scratch");
        return ExitCode::from(2);
    };
    if let Err(e) = std::fs::create_dir_all(&scratch) {
        eprintln!("entity-browser-node tree: {}: {e}", scratch.display());
        return ExitCode::from(1);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => return refuse(&Fatal { message: format!("cannot start an async runtime: {e}") }),
    };
    match runtime.block_on(builds::tree_of_dir(&dir, paths.as_deref(), &scratch)) {
        Ok(name) => {
            println!("{}", name.to_hex());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("entity-browser-node tree: {e}");
            ExitCode::from(1)
        }
    }
}

/// SIGTERM (`systemctl stop`, a logout, `kill`) or SIGINT (Ctrl-C). If the handlers cannot be
/// installed the process still stops on Ctrl-C through tokio's portable handler.
async fn wait_for_stop() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) {
            return tokio::select! {
                _ = term.recv() => "SIGTERM",
                _ = int.recv() => "SIGINT",
            };
        }
        log::warn!("signals: SIGTERM is not handled; Ctrl-C still stops B cleanly");
    }
    let _ = tokio::signal::ctrl_c().await;
    "Ctrl-C"
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_browser_backend::app_server::Assets;

    #[test]
    fn an_absent_path_is_absent_never_the_index() {
        assert!(EmbeddedAssets.get("/no-such-file.js").is_none());
        assert!(EmbeddedAssets.get("/../Cargo.toml").is_none());
    }

    #[test]
    fn wasm_is_served_as_wasm() {
        assert_eq!(mime_for("/entity-browser-0123_bg.wasm"), "application/wasm");
        assert_eq!(mime_for("/index.html"), "text/html; charset=utf-8");
        assert_eq!(mime_for("/no-extension"), "application/octet-stream");
    }

    #[test]
    fn every_embedded_path_is_served_exactly() {
        for (k, bytes) in embedded::ASSETS {
            let (got, _) = EmbeddedAssets.get(k).expect("an embedded path is served");
            assert_eq!(got.len(), bytes.len(), "{k}");
        }
    }
}
