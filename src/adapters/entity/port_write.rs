//! ⭐ **The port's write side is the SDK's** (`entity_sdk_port::write::PortWrite`, core-rust `-09-h`
//! step 1, `B-345`): the same trait, over the dispatch handle [`HostPeer::dispatch`] hands out, so the
//! page and B write through one engine. What stays here is [`PortWriter`], the page's spelling of a
//! port's handle while the page still calls it a writer.
//!
//! [`HostPeer::dispatch`]: entity_sdk_port::port::HostPeer::dispatch

pub use entity_sdk_port::write::PortWrite;

use entity_sdk_port::port::HostPeer;

use crate::adapters::entity::dispatch_ext::{DispatchExt, DispatchHandle};

/// A port's handle, by the page's name for it (S5 renames it away).
pub trait PortWriter: HostPeer {
    /// A cloneable writer for this peer's tree: `None` when the host routes no such peer. Unwraps an
    /// `OpenOnly` mark, which is for dispatches.
    fn writer(&self) -> Option<DispatchHandle> {
        self.dispatch().map(|d| DispatchHandle::from_dispatch(&d))
    }
}

impl<T: HostPeer + ?Sized> PortWriter for T {}
