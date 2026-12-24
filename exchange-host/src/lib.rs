//! **What this peer keeps current, and (from slice 3b) the duty that keeps it**
//! — `DESIGN-2026-12-07-g` §4–§6 and §12, `B-323`.
//!
//! A package because B keeps things current for the person too
//! (`REFERENCE-SUBSTRATE-COMPOSITIONS` §9.1 item 11): the page and B read the
//! same declarations through the same port. It drives `files-host`; `files-host`
//! never names it.

/// ⭐ The kept set: derived from the declarations the person already made, never
/// from open windows (DX §6.6, `AP77`).
pub mod declarations;

/// ⭐ The duty that keeps the kept set current: triggers, self-spacing and one
/// status per subject. The kinds are the host's ([`kept_current::Keeper`]).
pub mod kept_current;
