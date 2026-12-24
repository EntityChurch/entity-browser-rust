//! **The desktop's seams** (plan §3b Q4): the Tauri IPC bridge and what the app derives from the
//! desktop backend: its auth observability (`backend_auth`, `peer_auth`), how a managed peer is
//! shown (`peer_display`), a device waiting to be authorized (`device_authorizations`, `B-107`), and B
//! gone silent (`backend_silence`, `B-223`) — both said at the top of the layout (`top_banner`).

pub mod peer_auth;
pub mod backend_auth;
// ⭐⭐ **A device waiting to be authorized is VISIBLE, wherever you are**
// (`B-107` step 3). The cadence used to live in System Overview's `render_dom`,
// so the one surface that could tell a person about a refused device only asked
// the question while somebody was looking at it — and the cold boot does not
// open that window. App-lifetime now, with its own subscription (`D27`).
pub mod device_authorizations;
// ⭐ **B gone silent is VISIBLE, wherever you are** (`B-223`, `D27`): the same
// shape as the device banner, read from the kernel's liveness record for B.
pub mod backend_silence;
pub mod top_banner;
pub mod peer_display;
#[cfg(target_arch = "wasm32")]
pub mod tauri_ipc;
