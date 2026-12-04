//! Is this tab's storage durable, and is saving working?
//!
//! [`save`] is the save watcher's model: the figures and the one decision made
//! on them, pure and tested natively. It lives here, beside the watcher that
//! fills it, rather than in the System Monitor that reads it: a lower part may
//! not name the shell (`tools/part-map.py`). The watcher, the persistence
//! request and the banners are browser-only ([`web`]).

pub mod save;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;
