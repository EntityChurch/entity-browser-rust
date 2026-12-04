//! ⭐ **Cross-origin isolation — the three response headers that let an app use
//! more than one CPU** (`B-252`, entity-apps `BR-12`). A page may share memory
//! between threads (`SharedArrayBuffer`, what Nix's parallel build needs) only
//! when it is `crossOriginIsolated`, and it is that only when every response
//! says so. Measured 2026-12-01 (g): breaks nothing, isolates on localhost and
//! https, **never on a plain-http LAN address** (not a secure context — the
//! browser ignores the headers there, and the app runs on one CPU as before).
//!
//! * `Cross-Origin-Opener-Policy: same-origin` — a window we open is not handed
//!   our `window` (every external link is already `noopener`);
//! * `Cross-Origin-Embedder-Policy: credentialless` — a foreign image, video or
//!   font still loads, **without cookies**; not `require-corp`, which would
//!   refuse every foreign image a site shows;
//! * `Cross-Origin-Resource-Policy: cross-origin` — our own bytes may still be
//!   embedded by another isolated page (a published tree is public).
//!
//! ONE list, used by the desktop's app server (`app_server`) and spelled again
//! in `tools/cors-serve.py`, which no Rust reaches; `app_server`'s test and
//! `make e2e-worker` (served through that script) check each copy.
//! The app frame's half — `cross-origin-isolated *`, which Chrome needs and
//! Firefox does not — is `domain::apps::app_sandbox::FRAME_ALLOW`.

pub(crate) const ISOLATION_HEADERS: [(&str, &str); 3] = [
    ("Cross-Origin-Opener-Policy", "same-origin"),
    ("Cross-Origin-Embedder-Policy", "credentialless"),
    ("Cross-Origin-Resource-Policy", "cross-origin"),
];
