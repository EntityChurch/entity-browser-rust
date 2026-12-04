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
//! express `EXTENSION-TREE` §2's two independent dimensions, and the pure fold
//! that derives them from the L0 recursive answer.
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
//! ## ⛔ [`ChildListing::directories_visible`] is the load-bearing field
//!
//! It is `false` on the Worker arm, and will stay false until `B-93`(1) widens
//! `WireListingEntry` to mirror `ListingEntry`. **A caller whose prefix has
//! directory-shaped children must branch on it and withhold**, because the
//! alternative is what shipped: an empty `Ok(vec![])` that is indistinguishable
//! from *"the prefix is empty"* and is silent every boot
//! (`window_index::sweep_unreachable`, `AP87`).
//!
//! ⚠ **The converse is half the rule**, as with `D27` and `B-94`: a listing of a
//! **flat** prefix — every child a leaf binding — is correct on both arms and
//! must not branch on this field. `roster`, `peer_supersession` and
//! `site-origins` are all that shape.
//!
//! ## AP75
//!
//! The fold is `strip_prefix` + `splitn('/')` throughout — never a computed byte
//! offset — so a multi-byte segment name cannot panic it. There is a test.

use entity_store::LocationEntry;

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
}

impl ChildEntry {
    /// The child's last path segment — the name a caller usually wants as a key.
    #[cfg(any(test, feature = "probes"))]
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }

    /// `true` when nothing is bound at this child's own path.
    #[cfg(any(test, feature = "probes"))]
    pub fn is_directory_shaped(&self) -> bool {
        self.hash.is_none()
    }
}

/// The answer to an immediate-children listing, **plus whether this arm could
/// see directory-shaped children at all.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildListing {
    pub entries: Vec<ChildEntry>,
    /// `true` on the Direct arm. ⛔ `false` on the Worker arm until `B-93`(1):
    /// `WireListingEntry` is `{path, content_hash}`, so the worker host drops
    /// every hashless entry before it reaches the proxy. **An entry set from an
    /// arm with this `false` is a set of BOUND children only** — it is not the
    /// child set, and treating it as one is the defect `B-93` names.
    pub directories_visible: bool,
}

impl ChildListing {
    /// Bound children only — correct on both arms, and the only read a caller
    /// may make without branching on [`Self::directories_visible`].
    #[cfg_attr(not(test), allow(dead_code))] // the arm-safe read; only tests make it today
    pub fn bound(&self) -> impl Iterator<Item = &ChildEntry> {
        self.entries.iter().filter(|e| e.hash.is_some())
    }

    /// ⛔ The complete child set, **or `None` when this arm cannot answer.**
    ///
    /// Returning an `Option` rather than an empty `Vec` is the whole point of
    /// this module: the caller is forced to distinguish *"no children"* from
    /// *"this arm cannot see them"*, which is the distinction that was missing.
    pub fn all(&self) -> Option<&[ChildEntry]> {
        if self.directories_visible {
            Some(&self.entries)
        } else {
            None
        }
    }
}

/// Fold an L0 **recursive** listing down to the immediate children of `prefix`.
///
/// This is the Direct arm's adapter: `store().list()` returns every descendant
/// as a full path with a required hash, and this derives the §2 shape from it —
/// a child with a binding of its own keeps that hash, a child that only has
/// descendants gets `None`.
///
/// Pure and free-standing so the parsing — which is where this goes wrong — is
/// testable without a store, the same move `window_index::ids_in_listing` made.
///
/// `prefix` is normalized to end in `/` before matching, which makes the fold
/// **stricter** than the L0 scan it reads: a sibling prefix sharing a textual
/// prefix (`…/windows` vs `…/windows-archive/x`) is excluded rather than folded
/// into a bogus child. Every `app_paths` prefix helper already ends in `/`.
pub fn fold_to_children(entries: &[LocationEntry], prefix: &str) -> Vec<ChildEntry> {
    let base = if prefix.ends_with('/') {
        prefix.to_string()
    } else {
        format!("{prefix}/")
    };
    // BTreeMap: ascending by path, matching what both arms already sort to.
    let mut by_child: std::collections::BTreeMap<String, Option<entity_hash::Hash>> =
        std::collections::BTreeMap::new();
    for e in entries {
        // An entity bound AT the prefix itself is not a child of it.
        let Some(rest) = e.path.strip_prefix(&base) else {
            continue;
        };
        let mut seg = rest.splitn(2, '/');
        let head = seg.next().unwrap_or("");
        if head.is_empty() {
            continue;
        }
        let deeper = seg.next().is_some();
        let slot = by_child.entry(format!("{base}{head}")).or_insert(None);
        if !deeper {
            // The child binds an entity of its own. A prefix that is BOTH bound
            // and has descendants keeps its hash — §2's two dimensions are not
            // mutually exclusive, and the fold must not pick one.
            *slot = Some(e.hash);
        }
    }
    by_child
        .into_iter()
        .map(|(path, hash)| ChildEntry { path, hash })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(byte: u8) -> entity_hash::Hash {
        entity_hash::Hash::compute("test/child", &[byte])
    }

    fn le(path: &str, byte: u8) -> LocationEntry {
        LocationEntry {
            path: path.to_string(),
            hash: h(byte),
        }
    }

    /// ⭐ The defect, as a test: `…/windows/` has only directory-shaped
    /// children, and the fold must NAME them rather than return nothing.
    #[test]
    fn directory_shaped_children_are_named_with_no_hash() {
        let entries = vec![
            le("/P1/app/eb/workspace/windows/1/state", 1),
            le("/P1/app/eb/workspace/windows/1/results", 2),
            le("/P1/app/eb/workspace/windows/4/state", 3),
        ];
        let out = fold_to_children(&entries, "/P1/app/eb/workspace/windows/");
        assert_eq!(
            out,
            vec![
                ChildEntry {
                    path: "/P1/app/eb/workspace/windows/1".into(),
                    hash: None
                },
                ChildEntry {
                    path: "/P1/app/eb/workspace/windows/4".into(),
                    hash: None
                },
            ],
            "two windows, three bindings, zero of them AT a child's own path"
        );
        assert!(out.iter().all(|e| e.is_directory_shaped()));
        assert_eq!(out[0].name(), "1");
    }

    /// The flat case — `roster`, `peer_supersession`, `site-origins`. Correct on
    /// both arms, and the fold must be an identity on it.
    #[test]
    fn a_flat_prefix_of_leaf_bindings_folds_to_itself() {
        let entries = vec![le("/P1/app/eb/roster/PEERA", 1), le("/P1/app/eb/roster/PEERB", 2)];
        let out = fold_to_children(&entries, "/P1/app/eb/roster/");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].hash, Some(h(1)));
        assert_eq!(out[1].hash, Some(h(2)));
        assert!(out.iter().all(|e| !e.is_directory_shaped()));
    }

    /// §2's two dimensions are independent: a child that is bound **and** has
    /// descendants keeps its hash. The fold must not let the deeper entry
    /// clobber it, in either arrival order.
    #[test]
    fn a_child_that_is_both_bound_and_a_parent_keeps_its_hash() {
        for entries in [
            vec![le("/P1/a/b", 7), le("/P1/a/b/c", 8)],
            vec![le("/P1/a/b/c", 8), le("/P1/a/b", 7)],
        ] {
            let out = fold_to_children(&entries, "/P1/a/");
            assert_eq!(out.len(), 1, "one child, not two");
            assert_eq!(out[0].path, "/P1/a/b");
            assert_eq!(out[0].hash, Some(h(7)), "order must not decide this");
        }
    }

    /// A sibling sharing a textual prefix is NOT a child. The L0 scan can
    /// return it; the fold's normalized `/` is what excludes it.
    #[test]
    fn a_textual_prefix_sibling_is_not_folded_into_a_child() {
        let entries = vec![
            le("/P1/w/1/state", 1),
            le("/P1/w-archive/9/state", 2),
        ];
        // Prefix deliberately passed WITHOUT the trailing slash.
        let out = fold_to_children(&entries, "/P1/w");
        assert_eq!(out.len(), 1, "got {out:?}");
        assert_eq!(out[0].path, "/P1/w/1");
    }

    /// AP75 — a computed byte offset would panic here; `splitn` does not.
    #[test]
    fn multi_byte_segment_names_do_not_panic() {
        let entries = vec![le("/P1/f/\u{e9}t\u{e9}/state", 1), le("/P1/f/\u{65e5}\u{672c}", 2)];
        let out = fold_to_children(&entries, "/P1/f/");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name(), "\u{e9}t\u{e9}");
        assert_eq!(out[1].hash, Some(h(2)));
    }

    /// An entity bound at the prefix itself is not one of its children.
    #[test]
    fn a_binding_at_the_prefix_is_not_its_own_child() {
        let entries = vec![le("/P1/app/eb/roster", 1), le("/P1/app/eb/roster/PEERA", 2)];
        let out = fold_to_children(&entries, "/P1/app/eb/roster/");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].path, "/P1/app/eb/roster/PEERA");
    }

    /// ⛔ The accessor that carries the whole point: an arm that cannot see
    /// directory-shaped children must answer `None`, never an empty slice.
    #[test]
    fn an_arm_that_cannot_see_directories_answers_none_not_empty() {
        let blind = ChildListing {
            entries: Vec::new(),
            directories_visible: false,
        };
        assert!(blind.all().is_none(), "empty-and-blind must not read as empty");
        assert_eq!(blind.bound().count(), 0);

        let seeing = ChildListing {
            entries: Vec::new(),
            directories_visible: true,
        };
        assert_eq!(
            seeing.all().map(|s| s.len()),
            Some(0),
            "empty-and-seeing IS empty, and that is a different answer"
        );
    }
}
