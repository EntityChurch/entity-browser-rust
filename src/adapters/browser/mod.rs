//! **The browser's seams** (plan §3b Q4): bounded network reads (`net`), the multi-tab guard, the
//! capability probe, the frozen-frame watchdog and `FRAME SKIP` reporter (`frame_wedge`), the build
//! id the shell was loaded with, and failure capture (`diagnostics`). Each names `web_sys`/`js_sys`.

// Which build is this — read from the shell that loaded it (C5).
pub mod build_id;
#[cfg(target_arch = "wasm32")]
pub mod capabilities;
#[cfg(target_arch = "wasm32")]
pub mod multitab;
// Bounded network reads — the D23 chokepoint for every boot-path fetch.
pub mod net;
/// The page's byte source, the browser's `fetch` (`HostPeer::bytes`).
pub mod fetch_bin;
#[cfg(target_arch = "wasm32")]
pub mod diagnostics;
#[cfg(target_arch = "wasm32")]
pub mod watchdog;
// The on-screen keyboard: the page sized to what is visible, the focused field
// kept in view.
#[cfg(target_arch = "wasm32")]
pub mod keyboard_viewport;
pub mod frame_wedge;
// The notification centre: the top bar's bell and what it lists (toolset model §6).
pub mod notice_centre;
// A toast: an event that answers what the person just did (toolset model §6.2).
pub mod toast;
