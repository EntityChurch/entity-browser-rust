//! ⭐ **The vocabulary below every part** (`tools/part-map.py`, `base`): names
//! and helpers any module may use because they use nothing of ours.
//!
//! An item belongs here when a lower part needs it and it was living in a
//! higher one only because that is where it was first written (`window`,
//! `views`, `dom`). The higher module re-exports it, so moving it rewrites the
//! wrong-way callers and nothing else (`PLAN-2026-11-20-a` P4).

pub mod addr;
pub mod clock;
pub mod deployment;
pub mod ids;
pub mod webrtc;
