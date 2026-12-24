//! `B-93`(2) — **one name over two different read semantics, split into two.**
//!
//! `Peers::tree_listing_async` routed Direct to L0 `store().list()` — a
//! **recursive** prefix scan returning full paths with a *required* hash — and
//! Worker to L1 `peer.list()` — **immediate children only**, names, *optional*
//! hash, with the hashless ones dropped on the wire. Two arms, one method name,
//! two different questions. The L1 shape is the specified one
//! (`EXTENSION-TREE` §2), so the app code is what was wrong.
//!
//! This module carries the **immediate-children** semantics: the type that can
//! express `EXTENSION-TREE` §2's two independent dimensions. Since `B-345` S6
//! both arms answer it with the same L1 `list`, through the dispatch handle
//! (`DispatchHandle::children`); the Direct arm used to fold its recursive L0
//! scan down here, and that fold is gone with the second read.
//!
//! ## Why a type and not just a `Vec`
//!
//! §2: *"`hash` indicates entity binding, `has_children` indicates child path
//! existence. These are not mutually exclusive — implementations **MUST NOT
//! impose file-or-directory constraints on the location index.**"*
//! `entity_store::LocationEntry` is `{path, hash: Hash}` — a required hash — so
//! it **cannot name a directory-shaped child at all.** Every caller that wanted
//! one was therefore reading a listing that could not contain the answer.
//!
//! ## Both arms see a directory-shaped child
//!
//! Until `B-93`(1) the Worker arm could not: the worker wire's
//! `WireListingEntry` required a hash, so the host dropped every
//! directory-shaped child, and an empty `Ok(vec![])` read as *"the prefix is
//! empty"* (`window_index::sweep_unreachable`, silent every boot, `AP87`). The
//! listing carried a `directories_visible` flag so a caller could withhold.
//! PROTOCOL_VERSION=19 carries `hash: Option` and `has_children`, and the flag,
//! always `true` since, is gone.
//!
/// One **immediate child** of a listed prefix, in the shape `EXTENSION-TREE` §2
/// specifies: binding and child-existence are independent.
///
/// `path` is the child's fully qualified path (`/{peer_id}/…`, leading slash),
/// never a bare name — the qualified path *is* the data model, and both arms
/// already produce it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEntry {
    /// Fully qualified path of the child.
    pub path: String,
    /// `Some` when an entity is bound **at** `path`; `None` when `path` is
    /// directory-shaped — it has descendants but binds nothing itself.
    pub hash: Option<entity_hash::Hash>,
    /// `true` when `path` has descendants. Independent of `hash` (§2): a page
    /// that is also a section has both.
    pub has_children: bool,
}

impl ChildEntry {
    /// The child's last path segment — the name a caller usually wants as a key.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }

    /// `true` when nothing is bound at this child's own path.
    #[cfg(any(test, feature = "probes"))]
    pub fn is_directory_shaped(&self) -> bool {
        self.hash.is_none()
    }
}

/// The answer to an immediate-children listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildListing {
    pub entries: Vec<ChildEntry>,
}

impl ChildListing {
    /// Bound children only: the ones with an entity at their own path.
    pub fn bound(&self) -> impl Iterator<Item = &ChildEntry> {
        self.entries.iter().filter(|e| e.hash.is_some())
    }

    /// Every child, a directory-shaped one included.
    pub fn all(&self) -> &[ChildEntry] {
        &self.entries
    }
}
