//! ⭐⭐ **The kept set, derived** — `DESIGN-2026-12-07-g` §4, as corrected by §12, with the kinds moved
//! out to their own packages (`DESIGN-2026-12-08-j` §3, `B-341` 1c).
//!
//! DX §6.6: *intent is a durable declaration with a withdrawal act.* We mint none: **each kind says
//! which records the person already wrote declare it** ([`KeptKind::declared`](crate::kept_current::KeptKind::declared)),
//! read where they are written and withdrawn by the act that removes them. This module knows no kind:
//!
//! | kind | its package | declaration | withdrawn by |
//! |---|---|---|---|
//! | `feed` | `feed-host::kept` | a follow, `feed-follows/{author}` | unfollow |
//! | `folder` | `files-host::kept` | a folder member, `folder-members/{folder}/{remote}` | stop syncing |
//! | `conversation` | `files-host::kept` | a conversation keep (`B-333`) | stop keeping |
//! | `app-catalog` | the page (`domain::kept`), until the apps' records are a package's | an adoption | removing the app |
//!
//! **This is the population** (`AP77`): the peers kept in reach are [`reach_set`] of it, never the open
//! windows or the recent clicks (D3).

use std::collections::BTreeSet;

use entity_browser_host_port::port::{self, HostPeer};

/// One thing this peer keeps current: which kind, the kind's own id for it, and the peer it is kept
/// from. `id` is the kind's to spell and to read back (a feed's is the author; a folder's
/// `{folder}/{member}`); nothing else parses it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeptSubject {
    pub kind: &'static str,
    pub id: String,
    /// The peer whose tree holds what we keep.
    pub peer: String,
}

impl KeptSubject {
    pub fn new(kind: &'static str, id: impl Into<String>, peer: impl Into<String>) -> Self {
        KeptSubject { kind, id: id.into(), peer: peer.into() }
    }
}

/// A kept subject and the declaration that keeps it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kept {
    pub subject: KeptSubject,
    /// The record that declared it, in this peer's tree: what withdrawing removes.
    pub declared_at: String,
}

impl Kept {
    /// The peer this subject is kept from: whose tree holds what we keep.
    pub fn peer(&self) -> &str {
        &self.subject.peer
    }
}

/// The peers `kept` names: the population a reach policy keeps dialable (design §6), and nothing else.
pub fn reach_set(kept: &[Kept]) -> BTreeSet<String> {
    kept.iter().map(|k| k.peer().to_string()).collect()
}

/// A watch over every declaration prefix: dirty when what is kept may have changed. **Starts dirty**
/// (the port's contract), so the first look is a start-up pass.
pub struct Declarations {
    watch: Box<dyn port::Watch>,
}

impl Declarations {
    /// Over `prefixes`: every prefix the kinds read their declarations from.
    pub fn new(port: &dyn HostPeer, prefixes: &[String]) -> Self {
        Declarations { watch: port.watch(prefixes) }
    }

    /// Whether a declaration changed since the last call.
    pub fn take_changed(&self) -> bool {
        self.watch.take_dirty()
    }
}
