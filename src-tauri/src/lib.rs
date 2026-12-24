//! **The Tauri shell — a window, a tray, and 19 commands that forward.**
//!
//! ⭐⭐ **B is not here.** The backend peer, its listener, the HTTP app server,
//! the rendezvous mount, the router door, both log rings, the manager grant and
//! `config.toml` are [`entity_browser_backend`], which has no Tauri dependency
//! and does not know a window exists (`DESIGN-2026-11-26-i`). What is left in
//! this file is what a *different* shell would replace: the WebView, the tray,
//! the WebKit WebRTC switch, the embedded app bundle, and the IPC surface.
//!
//! ⛔ **The dependency runs one way: shell → backend, never backend → shell.**
//! The day something here is needed *by* B, it belongs in that crate instead —
//! and if it genuinely needs a window, B may not depend on it at all, because
//! *"nothing durable may depend on the window"* (operator, 11-12 and 11-26).
//!
//! # The two things this shell SUPPLIES, and they are the whole contract
//!
//! 1. **The app bundle.** `frontendDist` is embedded in *this* executable by
//!    `tauri-build`, so only this crate can resolve it — [`EmbeddedAssets`].
//! 2. ⛔ **The decision to die.** [`Backend::ensure_spa_server`] *returns* a
//!    [`Fatal`]; this crate turns it into `app.exit(1)` in [`refuse_the_run`].
//!    That is `B-130`, and it is the one behaviour in this file that is earned
//!    rather than structural: **a shell that logs it and carries on re-opens a
//!    measured bug** (two browsers silently served a six-day-old build from
//!    another process that held the port).
//!
//! # Why the commands are forwarders and nothing else
//!
//! A command body that did work would be work a windowless front end cannot
//! reach, and the whole point of the split is that *"technically we don't even
//! need tauri and could just load the webserver and websocket to the core rust
//! peer"* (operator, 2026-11-26). ⇒ **if a forwarder below grows a second
//! statement that is not error plumbing, that statement is in the wrong crate.**

use std::sync::Arc;

use tauri::Manager;

use entity_browser_backend::{
    app_server, backend_log, host, persistence, Backend, Fatal,
};

#[tauri::command]
fn webview_log(level: String, message: String) {
    match level.as_str() {
        "error" => log::error!("[webview] {}", message),
        "warn" => log::warn!("[webview] {}", message),
        "debug" => log::debug!("[webview] {}", message),
        "trace" => log::trace!("[webview] {}", message),
        _ => log::info!("[webview] {}", message),
    }
}


/// ⭐ **The app bundle is the SHELL's, and this is the whole of that seam**
/// (`DESIGN-2026-11-26-i` F1.5 seam 1). `frontendDist` is embedded in *this*
/// executable by `tauri-build`, so only this crate can resolve it; the backend
/// serves whatever `Assets` it is handed and has no opinion about where an app's
/// files live. A windowless binary supplies its own implementation — a
/// directory, or its own `include_bytes!` — and changes nothing below.
struct EmbeddedAssets(tauri::AppHandle);

impl app_server::Assets for EmbeddedAssets {
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
        let asset = self.0.asset_resolver().get(path.to_string())?;
        Some((asset.bytes, asset.mime_type))
    }
}

/// The asset source, as one expression. Four call sites need it and
/// `AP44`'s lesson is that a default consumed in four places must be **one
/// expression**, not four that agree today.
///
/// ⛔ Wrapped in `ExactPaths` because the resolver answers an absent path with
/// `index.html` (`B-231`): without it `/entity-deployment.json` came back `200`
/// + the SPA and every desktop called its own descriptor malformed.
fn assets(app: &tauri::AppHandle) -> Arc<dyn app_server::Assets> {
    let known: Vec<String> = app.asset_resolver().iter().map(|(k, _)| k.into_owned()).collect();
    Arc::new(app_server::ExactPaths::new(EmbeddedAssets(app.clone()), known))
}

/// The host's own state. One `Arc` per process — see [`Backend`]'s doc for why
/// two would each try to bind 4041.
fn backend(app: &tauri::AppHandle) -> Arc<Backend> {
    app.state::<Arc<Backend>>().inner().clone()
}

/// ⛔⛔ **`B-130`: a desktop that cannot serve what it says it serves REFUSES TO
/// RUN.** This is the shell's half of seam 3 — the backend states the fatal
/// condition and will not act on it, because only a shell knows whether dying
/// means `app.exit(1)`, a non-zero `main`, or a service restart.
///
/// Earned, not structural: this used to record the error for one System
/// Overview row and carry on, and the operator's two browsers then loaded a
/// six-day-old build from the process holding the port with nothing on screen
/// saying so. *A desktop that is not serving what it says it serves is not a
/// degraded desktop, it is a wrong one.*
///
/// ⚠ **`eprintln!` as well as `log::error!`, deliberately.** The refusal has to
/// reach somebody who ran the binary from a terminal and is about to wonder why
/// nothing opened; a log line alone is the diagnostic nobody is pointed at.
///
/// ⭐ **And a dialog when there is no terminal** (`B-130` item 1): a desktop
/// started from an app launcher prints to nowhere, so the window simply never
/// appeared. The exit waits for the dialog to be dismissed. With a terminal on
/// stderr the printed line is where the person is looking, and a dialog would
/// only add a click — or hang a scripted run that redirects nothing.
fn refuse_the_run(app: &tauri::AppHandle, fatal: &Fatal) {
    use std::io::IsTerminal;
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    log::error!("{}", fatal.message);
    eprintln!("\n!! entity-browser-tauri: refusing to run. {}\n", fatal.message);
    if std::io::stderr().is_terminal() {
        app.exit(1);
        return;
    }
    let handle = app.clone();
    app.dialog()
        .message(fatal.message.clone())
        .title("Entity Browser cannot start")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

/// Bring the app server up, and refuse the run if it cannot bind.
///
/// Every production caller of a peer-ensuring verb pairs it with this.
/// ⛔ **`autostart` deliberately does NOT** — it holds the well-known peer port
/// and must not also take 8081 because the production path wanted it.
fn ensure_spa_or_refuse(app: &tauri::AppHandle, backend: &Arc<Backend>) {
    if let Err(fatal) = backend.ensure_spa_server(assets(app)) {
        refuse_the_run(app, &fatal);
    }
}

// ---------------------------------------------------------------------------
// ⭐ The IPC surface — 19 forwarders, and nothing else
//
// Each one translates a `tauri::State` + JSON arguments into a call on
// `Backend` and hands the answer back. ⛔ **A body here that does more than
// forward (plus the app-server pairing, which is this crate's `B-130` duty) is
// logic a windowless front end cannot reach** — put it in the backend crate.
// ---------------------------------------------------------------------------

#[tauri::command]
fn create_backend_peer(
    backend: tauri::State<'_, Arc<Backend>>,
    label: Option<String>,
) -> Result<host::BackendPeerResponse, String> {
    backend.create_backend_peer(label)
}

#[tauri::command]
async fn start_backend_peer(
    backend: tauri::State<'_, Arc<Backend>>,
    peer_id: String,
    manager_peer_id: String,
) -> Result<host::BackendPeerResponse, String> {
    backend.start_backend_peer(peer_id, manager_peer_id).await
}

#[tauri::command]
fn stop_backend_peer(
    backend: tauri::State<'_, Arc<Backend>>,
    peer_id: String,
) -> Result<host::BackendPeerResponse, String> {
    backend.stop_backend_peer(peer_id)
}

#[tauri::command]
fn delete_backend_peer(
    backend: tauri::State<'_, Arc<Backend>>,
    peer_id: String,
) -> Result<(), String> {
    backend.delete_backend_peer(peer_id)
}

#[tauri::command]
fn list_backend_peers(
    backend: tauri::State<'_, Arc<Backend>>,
) -> Vec<host::BackendPeerResponse> {
    backend.list_backend_peers()
}

#[tauri::command]
fn list_unmanaged_identities() -> Vec<host::UnmanagedIdentityResponse> {
    host::list_unmanaged_identities()
}

#[tauri::command]
async fn set_backend_signaling_node(
    backend: tauri::State<'_, Arc<Backend>>,
    peer_id: String,
    enabled: bool,
) -> Result<host::BackendPeerResponse, String> {
    backend.set_backend_signaling_node(peer_id, enabled).await
}

#[tauri::command]
async fn set_backend_port_mapping(
    backend: tauri::State<'_, Arc<Backend>>,
    peer_id: String,
    enabled: bool,
) -> Result<host::BackendPeerResponse, String> {
    backend.set_backend_port_mapping(peer_id, enabled).await
}

#[tauri::command]
fn set_backend_app_server(
    backend: tauri::State<'_, Arc<Backend>>,
    app: tauri::AppHandle,
    peer_id: String,
    enabled: bool,
) -> Result<host::AppServerStatus, String> {
    backend.inner().set_backend_app_server(assets(&app), peer_id, enabled)
}

#[tauri::command]
fn app_server_status(backend: tauri::State<'_, Arc<Backend>>) -> host::AppServerStatus {
    backend.app_server_status()
}

#[tauri::command]
fn system_backend_store_stats(
    backend: tauri::State<'_, Arc<Backend>>,
) -> Option<host::BackendStoreStats> {
    backend.system_backend_store_stats()
}

#[tauri::command]
async fn ensure_system_backend(
    backend: tauri::State<'_, Arc<Backend>>,
    app: tauri::AppHandle,
    manager_peer_id: String,
) -> Result<host::BackendPeerResponse, String> {
    let resp = backend.ensure_system_backend(manager_peer_id).await?;
    // **It also brings the app server up on a FIRST launch.** `setup`'s restore
    // ran before this peer existed, so without this a fresh install serves the
    // SPA only from its second launch — the launch nobody verifying a fresh
    // install performs.
    ensure_spa_or_refuse(&app, backend.inner());
    Ok(resp)
}

#[tauri::command]
async fn set_system_backend_enabled(
    backend: tauri::State<'_, Arc<Backend>>,
    app: tauri::AppHandle,
    enabled: bool,
    manager_peer_id: String,
) -> Result<host::BackendPeerResponse, String> {
    let resp = backend.set_system_backend_enabled(enabled, manager_peer_id).await?;
    if enabled {
        ensure_spa_or_refuse(&app, backend.inner());
    }
    Ok(resp)
}

#[tauri::command]
fn set_backend_log_level(level: String) -> Result<(), String> {
    backend_log::set_level(&level)
}

#[tauri::command]
fn get_backend_log_level() -> String {
    backend_log::current_level()
}

#[tauri::command]
fn system_backend_share_path() -> Option<String> {
    host::system_backend_share_path()
}

#[tauri::command]
fn backend_log_tail(after: u64) -> backend_log::LogTail {
    backend_log::tail(after)
}

#[tauri::command]
fn backend_access_log_tail(after: u64) -> entity_browser_backend::access_log::AccessTail {
    entity_browser_backend::access_log::tail(after)
}

/// JavaScript that intercepts console.log/warn/error and forwards
/// to the Tauri backend via invoke("webview_log").
/// Also installs a global error handler to catch WASM crashes.
const CONSOLE_BRIDGE_JS: &str = r#"
(function() {
    if (window.__ENTITY_CONSOLE_BRIDGE__) return;
    window.__ENTITY_CONSOLE_BRIDGE__ = true;
    const T = window.__TAURI__;
    if (!T || !T.core || !T.core.invoke) return;
    const orig = { log: console.log.bind(console), warn: console.warn.bind(console), error: console.error.bind(console), debug: console.debug.bind(console) };
    function forward(level, args) {
        try {
            const msg = Array.from(args).map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ');
            T.core.invoke('webview_log', { level: level, message: msg });
        } catch(e) {}
    }
    console.log = function() { orig.log.apply(null, arguments); forward('info', arguments); };
    console.warn = function() { orig.warn.apply(null, arguments); forward('warn', arguments); };
    console.error = function() { orig.error.apply(null, arguments); forward('error', arguments); };
    console.debug = function() { orig.debug.apply(null, arguments); forward('debug', arguments); };

    // Catch uncaught errors (including WASM RuntimeError).
    window.addEventListener('error', function(e) {
        forward('error', ['[UNCAUGHT] ' + e.message + ' at ' + (e.filename || '?') + ':' + (e.lineno || '?')]);
        if (e.error && e.error.stack) {
            forward('error', ['[STACK] ' + e.error.stack]);
        }
    });
    window.addEventListener('unhandledrejection', function(e) {
        forward('error', ['[UNHANDLED PROMISE] ' + (e.reason || e)]);
    });

    // Monitor WASM memory usage — log periodically and on errors.
    function logWasmMemory(label) {
        try {
            // wasm-bindgen exposes the memory object on the WASM instance
            var mem = null;
            if (typeof wasm_bindgen !== 'undefined' && wasm_bindgen.memory) {
                mem = wasm_bindgen.memory();
            }
            if (mem && mem.buffer) {
                var mb = (mem.buffer.byteLength / 1048576).toFixed(1);
                forward('info', ['[WASM memory] ' + label + ': ' + mb + 'MB']);
            }
        } catch(e) {}
    }
    // Log memory after init settles.
    setTimeout(function() { logWasmMemory('after-init'); }, 2000);
    setTimeout(function() { logWasmMemory('steady-state'); }, 10000);

    orig.log('[console bridge] attached');
    forward('info', ['[console bridge] attached and forwarding to stdout']);
})();
"#;


/// **The process outlives its window** (`B-124` step 1). The desktop is its
/// native peer, so closing the window hides it and the peer keeps running; the
/// tray is how you get back (open the window, open the app in a real browser,
/// Quit). Set only when a tray was actually built — with no tray, closing the
/// window exits as before, because a hidden window nobody can reach is a trap.
struct TrayUp(std::sync::atomic::AtomicBool);

/// Bring the main window back: show, un-minimize, focus.
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Open the app in the person's real browser, from this desktop's app server.
/// `localhost`, always: it is the one origin on this machine that is a secure
/// context (service worker, OPFS), and origins are identities
/// (`MODEL-DESKTOP-PEERS-ORIGINS-AND-PROCESSES` §1) — one fixed origin means
/// one browser peer, not a new stranger per address.
fn open_in_browser(app: &tauri::AppHandle) {
    let Some(port) = backend(app).app_server_port() else {
        log::warn!("tray: the app server is not serving, so there is nothing to open in a browser");
        return;
    };
    let url = format!("http://localhost:{port}/");
    #[cfg(target_os = "linux")]
    let opened = std::process::Command::new("xdg-open").arg(&url).spawn();
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(target_os = "windows")]
    let opened = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn();
    match opened {
        Ok(_) => log::info!("tray: opened {url} in the browser"),
        Err(e) => log::warn!("tray: could not open {url} in a browser: {e}"),
    }
}

/// Build the tray. **Never fatal**: `libappindicator-sys` PANICS when neither
/// `ayatana-appindicator3` nor `appindicator3` is installed, so the build runs
/// under `catch_unwind`, and a desktop without a tray keeps today's behaviour
/// (closing the window quits) rather than failing to start.
fn build_tray(app: &tauri::App) -> bool {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> tauri::Result<()> {
        let open = MenuItem::with_id(app, "open", "Open window", true, None::<&str>)?;
        let browser = MenuItem::with_id(app, "browser", "Open in browser", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &browser, &quit])?;
        let mut tray = TrayIconBuilder::with_id("main")
            .menu(&menu)
            .tooltip("Entity — the native peer is running")
            .on_menu_event(|app, event| match event.id().as_ref() {
                "open" => show_main_window(app),
                "browser" => open_in_browser(app),
                "quit" => app.exit(0),
                _ => {}
            });
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(app)?;
        Ok(())
    }));
    match built {
        Ok(Ok(())) => {
            log::info!("tray: up — closing the window hides it; the native peer keeps running");
            true
        }
        Ok(Err(e)) => {
            log::warn!("tray: not available ({e}) — closing the window will quit");
            false
        }
        Err(_) => {
            log::warn!("tray: no appindicator library on this system — closing the window will quit");
            false
        }
    }
}

/// Quit the desktop: the window's way to do what the tray's Quit does, for a
/// desktop whose tray is not visible.
#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    log::info!("quit requested from the window");
    app.exit(0);
}

/// Is the tray up? The window asks, to decide whether to offer its own Quit.
#[tauri::command]
fn tray_status(tray: tauri::State<'_, TrayUp>) -> bool {
    tray.0.load(std::sync::atomic::Ordering::Relaxed)
}

/// Test-only autostart entry point. Drives the same production listener-start
/// path as a real user click, without a click. No manager peer in this headless
/// context (empty manager → grant seed skipped); its own `autostart` label
/// keeps a stable per-test identity distinct from the `system-backend` peer.
async fn autostart_listener(
    app_handle: &tauri::AppHandle,
) -> Result<(String, String), String> {
    backend(app_handle).ensure_autostart_peer().await
}

/// **Ask the WebView for WebRTC.** Necessary on any WebKit that has it — and
/// **measured inert on every Linux WebKitGTK we can currently get**, which is
/// the finding this function exists to carry.
///
/// # What is actually true, measured rather than reasoned
///
/// `WebKitSettings:enable-webrtc` is **default FALSE** and `wry` sets neither it
/// nor `enable-media-stream` (`webrtc` has **zero occurrences** in
/// `wry-0.55.1/src`). That is real, and it is *not* the whole story: turning it
/// on changes nothing, because the distro builds do not compile the bindings in
/// at all. Probed with PyGObject against a real `WebKitWebView` on a **secure**
/// origin, three ways of setting the property (off / after construction / at
/// construction):
///
/// | build | `enable-webrtc` | `RTCPeerConnection` | `MediaStream` | `navigator.mediaDevices` |
/// |---|---|---|---|---|
/// | Debian 2.50.6 (our image) | False → True | **undefined** | function | object |
/// | Fedora 43 2.50.5 (this host) | False → True | **undefined** | function | object |
///
/// `MediaStream` and `mediaDevices` being present is what makes this diagnosable
/// rather than confusing: media-stream IS compiled in, WebRTC is not. (An
/// earlier probe on an `http://` origin showed `mediaDevices` undefined too and
/// nearly sent this the wrong way — WebKit gates it on a secure context, and the
/// Tauri WebView's origin *is* secure. Measure on the origin the app uses.)
///
/// So this call is kept because it is required the moment a WebKit build with
/// WebRTC appears, and because Tauri's macOS/Windows WebViews are a different
/// engine entirely — but **it does not, today, give a Linux desktop WebRTC.**
/// What the user gets instead is the truth: `readiness::warn_if_no_webrtc_api`
/// puts a red banner on the screen at boot.
///
/// # Why this took three sessions to find
///
/// **Nothing fails loudly, and the half that keeps working is the half you look
/// at.** `meet` is an ordinary WebSocket call to the rendezvous node, so two
/// devices find each other, exchange peer-ids and *appear* paired; then every
/// establishment fails, in both directions, for a reason no surface mentioned.
/// Reported as three separate bugs — *"that device didn't answer"* in the
/// browser's chat, *"no transport profile for peer"* from the desktop's file
/// transfer, and a File Transfer window that never lists anything. One cause.
/// Every WebRTC gate we own is browser↔browser, so none of them could see it.
///
/// The app's own preflight was right all along: `readiness`'s `webrtc-api` row
/// reads `RTCPeerConnection` and reports `FAIL` when it is absent. Nobody ran
/// `net` on the desktop — the standing lesson about a diagnostic nobody is
/// pointed at, arriving from the other side.
///
/// # The GStreamer half, also necessary and also not sufficient
///
/// WebKit's WebRTC backend is GStreamer and needs `webrtcbin` / `nice` / `dtls`
/// / `srtp`. The image shipped `-plugins-base` and `-plugins-good` only
/// (measured: `libgstrtpmanager.so` and none of the rest), so the `Dockerfile`
/// grew `-plugins-bad` + `-nice` in the same commit. Inert until the bindings
/// exist, and listed here so nobody has to rediscover which half was missing.
#[cfg(target_os = "linux")]
fn enable_webview_webrtc(app: &tauri::App) {
    use webkit2gtk::{SettingsExt, WebViewExt};

    let Some(window) = app.webview_windows().values().next().cloned() else {
        log::warn!("webrtc: no webview window to configure");
        return;
    };
    // `with_webview` runs on the UI thread; the closure must be `Send`, so it
    // carries nothing but the setting it flips.
    let result = window.with_webview(|platform| {
        let webview = platform.inner();
        let settings = WebViewExt::settings(&webview);
        match settings {
            Some(s) => {
                let before = s.enables_webrtc();
                s.set_enable_webrtc(true);
                // Implied by `enable-webrtc` per the property docs, set anyway:
                // relying on an implication we do not control is how this
                // regresses silently on a WebKit that changes its mind.
                s.set_enable_media_stream(true);
                log::info!(
                    "webrtc: WebView enable-webrtc {} -> {} (was off by default; \
                     without it RTCPeerConnection does not exist and no peer can \
                     ever connect to this desktop)",
                    before,
                    s.enables_webrtc(),
                );
            }
            None => log::error!("webrtc: the WebView exposed no settings object"),
        }
    });
    if let Err(e) = result {
        // Loud: everything peer-to-peer on this device depends on it, and the
        // failure is otherwise indistinguishable from a NAT problem.
        log::error!("webrtc: could not reach the WebView to enable it: {e}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Capture the backend peer's `tracing` output → stdout. Without this the
    // entity-peer runtime (handshake, dispatch, write handling, errors) is
    // dropped — the backend runs dark (DESIGN-SYSTEM-BACKEND-PEER §2). Default
    // `info`; override with RUST_LOG (e.g. `RUST_LOG=info,entity_peer=debug`).
    // Independent of tauri-plugin-log, which handles the `log` crate (the
    // webview console bridge). `try_init` so a double-init never panics.
    // Install the backend's `tracing` subscriber: a reload-able level filter
    // (the System Backend window changes it live) feeding an ANSI-colored fmt
    // layer that tees into the ring buffer (window's log stream, DESIGN §4) and
    // stdout. ANSI is kept on — the window converts the escapes to colored HTML
    // (`crate::ansi`), the terminal shows them natively.
    backend_log::init_tracing();

    // The code the last `app.exit(code)` asked for; `run` would exit 0 (below).
    let mut exit_code = 0;
    tauri::Builder::default()
        // FIRST, per the plugin: a second launch must hand over before this
        // one binds anything. It shows the running desktop's window.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            log::info!("second launch: showing the running desktop's window");
            show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                ])
                .level(log::LevelFilter::Info)
                .build(),
        )
        // ⭐ ONE value, ONE `Arc`, for the whole process. Two `tauri::State`
        // registrations (`BackendPeers` + `SpaServer`) became `Backend`, which a
        // reconciler or a handler body on B can also hold — `tauri::State` is
        // reachable from a command and nowhere else (`DESIGN-2026-11-26-i` seam 2).
        //
        // ⚠ **Nothing logs in here.** This argument is evaluated while the
        // builder is still being assembled, before `tauri-plugin-log` installs a
        // logger, so every `log::` call in it is DROPPED — which is how the one
        // line explaining why a box with 1500 identities shows three became
        // invisible. The diagnostics are in `setup`.
        .manage(Arc::new(Backend::load()))
        .manage(TrayUp(std::sync::atomic::AtomicBool::new(false)))
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let tray_up = window.state::<TrayUp>().0.load(std::sync::atomic::Ordering::Relaxed);
                if tray_up {
                    api.prevent_close();
                    let _ = window.hide();
                    log::info!("window hidden; the native peer keeps running (tray → Quit to stop)");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            webview_log,
            create_backend_peer,
            start_backend_peer,
            stop_backend_peer,
            delete_backend_peer,
            list_backend_peers,
            list_unmanaged_identities,
            set_backend_app_server,
            app_server_status,
            set_backend_signaling_node,
            set_backend_port_mapping,
            ensure_system_backend,
            set_system_backend_enabled,
            quit_app,
            tray_status,
            backend_log_tail,
            backend_access_log_tail,
            system_backend_share_path,
            system_backend_store_stats,
            set_backend_log_level,
            get_backend_log_level,
        ])
        .setup(|app| {
            log::info!("Tauri backend starting");
            #[cfg(unix)]
            stop_on_signal(app.handle().clone());

            // Report the shared store from HERE, not from `load_all_peers`.
            //
            // `.manage({ … })` is an argument expression evaluated while the
            // builder is still being assembled — `tauri_plugin_log` installs its
            // logger at run time, so every `log::` call inside that block is
            // DROPPED. The one line explaining why a box with 1500 identities in
            // `~/.entity/peers` shows three was therefore invisible, which is the
            // precise failure this file warns about: a diagnostic that does not
            // reach the person who needs it is not a diagnostic. (Found by
            // grepping a real boot log for it and getting nothing.)
            let unmanaged = persistence::count_unmanaged_identities();
            if unmanaged > 0 {
                log::info!(
                    "{} identit{} in the shared peer store are not managed by Tori and were \
                     not adopted (~/.entity/peers is shared with the CLI, the conformance \
                     harness and sibling fixtures; ours carry the desktop's ownership mark)",
                    unmanaged,
                    if unmanaged == 1 { "y" } else { "ies" },
                );
            }

            // Restore the persisted "serve the SPA" preference. Bound here
            // rather than lazily on first request: the whole point is that a
            // person can walk to another device and type a URL, and a server
            // that starts when the app is next asked about it would not be
            // listening when they got there.
            // Covers a RETURNING install, whose peers are already on disk. A
            // first launch has none yet and is covered by
            // `ensure_system_backend` — see `ensure_spa_server`.
            // Both fixed ports are checked before anything binds: a desktop
            // that cannot listen where it says it listens refuses to run.
            if let Err(e) = host::preflight_peer_port() {
                refuse_the_run(app.handle(), &Fatal { message: e });
                return Ok(());
            }
            ensure_spa_or_refuse(app.handle(), &backend(app.handle()));
            // **Ask the WebView for WebRTC, and log what we get.** The
            // property is off by default and nothing in our stack turned it on
            // — but see `enable_webview_webrtc`: on the Linux WebKit builds
            // that exist today the bindings are not compiled in either way, so
            // this is the necessary half of a fix whose other half is not ours.
            // The user-visible half is the boot banner in `readiness`.
            #[cfg(target_os = "linux")]
            enable_webview_webrtc(app);

            let tray_up = build_tray(app);
            app.state::<TrayUp>().0.store(tray_up, std::sync::atomic::Ordering::Relaxed);

            // Inject console bridge as early as possible, retrying until the
            // Tauri JS API is available. The bridge also installs global error
            // handlers to catch WASM crashes.
            if let Some(window) = app.webview_windows().values().next().cloned() {
                std::thread::spawn(move || {
                    // Try multiple times with short delays — the WebView needs
                    // a moment to load the page and Tauri JS API.
                    for attempt in 1..=20 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        match window.eval(CONSOLE_BRIDGE_JS) {
                            Ok(_) => {
                                log::info!("Console bridge injected (attempt {})", attempt);
                                break;
                            }
                            Err(e) => {
                                if attempt == 20 {
                                    log::error!("Console bridge injection failed after 20 attempts: {}", e);
                                }
                            }
                        }
                    }
                });
            }

            // E2E hook: when ENTITY_BROWSER_AUTOSTART_LISTENER=1 is set,
            // immediately bring up a backend peer + WS listener and print
            // a single parseable line to stdout. The Phase 14 E2E test
            // (tests/e2e_worker.rs) spawns this binary, scrapes the
            // line, and uses ws_addr as the ConnectPeer target.
            // Outside of tests this env var is never set, so production
            // behavior is unchanged.
            // The production start: the native peer comes up with the
            // process, not with the window. Skipped under the E2E hook below,
            // which brings up its own `autostart` peer on the well-known port
            // and must keep getting it.
            if std::env::var("ENTITY_BROWSER_AUTOSTART_LISTENER").is_err() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let b = backend(&handle);
                    b.start_at_launch().await;
                    ensure_spa_or_refuse(&handle, &b);
                });
            }

            if std::env::var("ENTITY_BROWSER_AUTOSTART_LISTENER").is_ok() {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    match autostart_listener(&handle).await {
                        Ok((pid, ws_addr)) => {
                            // Newline-terminated, stable prefix so the
                            // test can grep for it deterministically.
                            println!(
                                "ENTITY_BACKEND_LISTENER_READY peer_id={} ws_addr={}",
                                pid, ws_addr
                            );
                        }
                        Err(e) => {
                            eprintln!("ENTITY_BACKEND_LISTENER_FAILED {}", e);
                        }
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |app, event| {
            // ⛔ **The code `app.exit(code)` asked for is ours to carry.** `run`
            // ends the process through the event loop, which exits **0**
            // whatever was asked: the code reaches us only on `ExitRequested`.
            // Until this, every refusal to run exited 0, so a supervisor or a
            // script read a desktop that would not start as a clean stop.
            if let tauri::RunEvent::ExitRequested { code: Some(code), .. } = event {
                exit_code = code;
            }
            // ⭐ **Every exit stops B first** (`B-202`): the tray's Quit, the
            // window's, a refusal's `app.exit(1)` and a signal all arrive here.
            // Until this, each was a kill. The store needs no drain (SQLite has
            // kept every reported write); what a stop sends is the router's
            // delete of an open port mapping, and a bound keeps a silent router
            // from holding the exit.
            if let tauri::RunEvent::Exit = event {
                let clean = tauri::async_runtime::block_on(backend(app).shutdown(SHUTDOWN_BOUND));
                if !clean {
                    // Non-zero, whatever code the exit asked for: a stop that
                    // left a door open is not a clean one.
                    std::process::exit(1);
                }
                if exit_code != 0 {
                    std::process::exit(exit_code);
                }
            }
        });
}

/// How long an exit waits for B's stop. A release against a router that does
/// not answer costs ~3.5 s (two protocols, `port_mapping::RETRIES` each); the
/// field's `TimeoutStopUSec` is 45 s, so a supervisor's patience is not the limit.
const SHUTDOWN_BOUND: std::time::Duration = std::time::Duration::from_secs(5);

/// SIGTERM (a logout, `systemctl stop`, `kill`) and SIGINT (Ctrl-C under
/// `make tauri-run`) become `app.exit(0)`, so they take the same road as a Quit
/// (`B-202`). ⛔ **The stop is not designed here**: what a supervisor may ask of
/// an instance is arch's (`system/workload`); this only stops dying mid-stop.
#[cfg(unix)]
fn stop_on_signal(app: tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    tauri::async_runtime::spawn(async move {
        let (mut term, mut int) = match (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) {
            (Ok(t), Ok(i)) => (t, i),
            (Err(e), _) | (_, Err(e)) => {
                log::warn!("signals: not handled ({e}); a SIGTERM ends B without a stop");
                return;
            }
        };
        let name = tokio::select! {
            _ = term.recv() => "SIGTERM",
            _ = int.recv() => "SIGINT",
        };
        log::info!("{name}: stopping the backend, then exiting");
        app.exit(0);
    });
}
