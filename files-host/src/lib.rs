//! **The folder loop as a package** — `APP-CONVENTION-FILES` Am. 10's host
//! behaviour, written once and run by the page (both arms) and by B
//! (`DESIGN-2026-11-27-j` §6 S3).
//!
//! Every leg is written against `DispatchHandle` or nothing at all, and the
//! scheduler (`KeptSync`) against [`port::FolderPeer`] (S4.1). B's side of
//! the port is one impl over its `PeerContext` (S4.2); the page's is the app's,
//! over its `Peers` façade. What takes a `WriterHandle`, a window watch or the app's
//! words is still in the app, which re-exports each module at its old path.

/// Byte sizes: the in-memory ceiling on a file held whole, and how a size reads.
pub mod bytes;
/// A line diff of two texts, for showing a person what differs (`B-136`).
pub mod line_diff;
/// ⭐ The spawner is the host's (seam 4): a host installs one on its thread.
pub mod spawn;
/// ⭐ What the scheduler needs from the peer it runs on (S4.1).
pub mod port;
/// A blob over the content store, answered synchronously when the store can.
pub mod blob;

/// The person's folders at the convention's address (`APP-CONVENTION-FILES`).
pub mod person_files;
/// Keep a folder current from each of its members: `pull` plus a byte pass (`B-122`).
pub mod folder_sync;
/// ⭐ Which peers this peer pulls each folder from: one record per `(folder, remote)`,
/// the same id at both ends (`DESIGN-2026-11-27-s`, FILES A6-1/A7).
pub mod members;
/// `app/folder-sync:join`: ask a peer to join a folder; it writes its own records (PROVISIONAL).
pub mod join_handler;
/// A file's bytes, offered and held (`B-153`).
pub mod file_offer;
/// Shares: what is offered to whom, and its withdrawal.
pub mod share;
