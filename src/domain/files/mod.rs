//! **The person's files, and the models being unwound onto them** (plan §3b Q4). `person_files`
//! is the convention's address (`APP-CONVENTION-FILES`, `B-106`) and `folder_sync` keeps a shared
//! folder on this peer (`B-122`). `file_kinds` + `user_files` + `kept_files` are the File Manager's
//! legacy model, whose private-vs-shared is a second permission system being unwound onto grants
//! (`AP57`, `B-9`); `local_files`, `file_tree` and `file_offer` are the nouns, the directory view
//! and the serving side. The cycle among them waits on `B-106` step 3; this directory makes it one
//! place to look, not a fix.

// The browser's serving side of a file transfer (`system/content` + an offer
// manifest). Staged: the native proof and the window wiring land together with
// its consumers, so the offer/pull entry points have no caller yet.
#[allow(dead_code)]
pub mod file_offer;
/// Save a file to this device: the closure walk into a browser download (wasm).
#[cfg(target_arch = "wasm32")]
pub mod device_save;
pub mod kept_files;
// ⭐ Output an app hands over with no place lands in the person's files (`B-244`).
pub mod app_output;
pub mod user_files;
// ⭐⭐ `APP-CONVENTION-FILES`' records — **the person's files at the address the
// convention gives them** (`B-106` step 1): `files/{id}/` with its label record
// inside the prefix, so a folder has an **identity** two of the person's devices
// can hold between them. Written BESIDE `user_files` and `kept_files`; nothing
// is moved, because a migration moves a person's bytes (`R8`) and is its own
// increment with its own read-back gate.
pub mod person_files;
// ⭐⭐ Keep a folder another peer shared, on this peer: `pull` + a byte pass,
// and *kept* only when every byte is here (`B-122`).
pub mod folder_sync;
// ⭐⭐⭐ `FILES-THREE-MEMBERS`: the convention's model (one folder, the same id, every
// member pulls from every other) on `pull_folder` and the share alone (`HANDOFF-2026-11-27-r`).
#[cfg(test)]
mod three_members_tests;
// A measurement, `#[ignore]`d: the store by type under two-member sync
// (workbench-go `-30-a`'s question, asked of core-rust).
#[cfg(test)]
mod accumulation_probe_tests;
pub mod file_kinds;
// ⭐ The directory noun over the five places (`B-83`) — pure, derived, and the
// thing `dom::files` renders instead of a flat row list. Folders live INSIDE a
// place, never as one: a place carries the private/listed distinction, so a
// place-as-folder would put privacy back in a prefix (`AP57`, `B-9`).
pub mod file_tree;
// ⭐ `DOMAIN-LOCAL-FILES`' file/folder nouns, named once for this host (`B-75`
// increment 1, on `K-12`) — the vocabulary the five models above converge onto
// (`B-83`). Staged: the read half and the formatters have consumers; the tags
// are spelled here before anything writes one, which is the point of the
// increment (the lane was open and unused).
pub mod local_files;
