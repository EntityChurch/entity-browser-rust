//! **The person's files serve their own bytes** — the `app/files` handler
//! (`B-189`). Its body, its grant and its request shape live in
//! `entity_browser_files_handler` (`files-handler/`), a package of its own so the
//! Worker binary registers the same handler without linking the app library.
//! This module re-exports it at the path the app has always named.

pub use entity_browser_files_handler::*;
