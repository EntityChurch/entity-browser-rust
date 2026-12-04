//! The allocator, watched — so running out of memory is a reported death, not a frozen screen.
//!
//! **What this exists for (`B-153`, plan `PLAN-2026-11-15-a` §3.1).** When an allocation fails,
//! Rust calls `handle_alloc_error`, which aborts: one `unreachable executed` trap, and the
//! instance never runs our code again. The shell's dead-instance detector (`index.html`) needs
//! *five* traps to call an instance dead, because one trap is usually one freed closure — and
//! after an OOM nothing calls in again, so it stopped at `isolated` and drew nothing. Measured: a
//! 40 × 10 MiB upload trapped at file 22, and the person saw the last frame, frozen.
//!
//! A trap's stack cannot tell the detector it was an OOM: the debug build names `rust_oom`, the
//! release build strips names. **The allocator can**, so it records the size it could not
//! satisfy, and the detector asks for it ([`entity_alloc_failed_bytes`]) when a trap arrives.
//! A trap with a recorded failure is conclusive on its own.
//!
//! **The failure path does no work that could itself allocate**: two relaxed stores, then `null`
//! back to the caller. A `try_reserve` that fails and recovers leaves a record behind, and that is
//! correct: the record decides nothing until a trap arrives.
//!
//! ⚠ **`?allocfail=<bytes>` is a test affordance, not a knob** — the same shape and reason as
//! `?deadinstance=`: it makes the allocator refuse any single request of at least that size, so
//! the real path from Rust's abort to the banner is reachable from a gate without filling 2 GiB.
//! Nothing in the product sets it. Everything after the refusal is production code.
//!
//! **Scope: this instance only.** The Worker bin is another instance with its own allocator, and
//! its traps never reach the page's `error` listener (`PLAN-2026-11-15-a` §P0.6).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use wasm_bindgen::prelude::*;

/// The size of the last allocation that could not be satisfied. 0 = none since start.
static FAILED_BYTES: AtomicUsize = AtomicUsize::new(0);
/// How many allocations have failed since start.
static FAILURES: AtomicUsize = AtomicUsize::new(0);
/// `?allocfail=` — refuse any single request at least this large. 0 = off.
static REFUSE_FROM: AtomicUsize = AtomicUsize::new(0);
/// Bytes our code holds right now (allocated minus freed). Beside the grown
/// memory it tells a high-water mark from live use: WASM memory never shrinks,
/// so *grown* keeps a peak for the session while *in use* comes back down.
static IN_USE: AtomicUsize = AtomicUsize::new(0);
/// The most [`IN_USE`] has been since the page loaded: the live peak, which
/// *grown* overstates by whatever the allocator could not reuse. The two apart
/// say whether a high-water mark was held or fragmented (`B-153` P3).
static PEAK_IN_USE: AtomicUsize = AtomicUsize::new(0);

/// The ceiling `build.rs` linked this binary with (`emit_wasm_memory_limits`).
pub const MAX_MEMORY_BYTES: usize = {
    let s = env!("ENTITY_WASM_MAX_MEMORY").as_bytes();
    let mut n = 0usize;
    let mut i = 0;
    while i < s.len() {
        n = n * 10 + (s[i] - b'0') as usize;
        i += 1;
    }
    n
};

pub struct Watched;

#[global_allocator]
static ALLOCATOR: Watched = Watched;

#[inline]
fn note(size: usize, p: *mut u8) -> *mut u8 {
    if p.is_null() {
        FAILED_BYTES.store(size, Relaxed);
        FAILURES.fetch_add(1, Relaxed);
    } else {
        let now = IN_USE.fetch_add(size, Relaxed) + size;
        PEAK_IN_USE.fetch_max(now, Relaxed);
    }
    p
}

#[inline]
fn refused(size: usize) -> bool {
    let from = REFUSE_FROM.load(Relaxed);
    from != 0 && size >= from
}

unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size()) {
            return note(layout.size(), std::ptr::null_mut());
        }
        note(layout.size(), System.alloc(layout))
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size()) {
            return note(layout.size(), std::ptr::null_mut());
        }
        note(layout.size(), System.alloc_zeroed(layout))
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if refused(new_size) {
            return note(new_size, std::ptr::null_mut());
        }
        let p = System.realloc(ptr, layout, new_size);
        if p.is_null() {
            return note(new_size, p);
        }
        // The old block is gone (moved or resized in place): count the change.
        // (A move holds both for an instant; the peak does not count that.)
        if new_size >= layout.size() {
            let grew = new_size - layout.size();
            let now = IN_USE.fetch_add(grew, Relaxed) + grew;
            PEAK_IN_USE.fetch_max(now, Relaxed);
        } else {
            IN_USE.fetch_sub(layout.size() - new_size, Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        IN_USE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(ptr, layout)
    }
}

/// Read `?allocfail=<bytes>` once, at start. See the module doc: a test affordance.
pub fn arm_from_url() {
    let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) else {
        return;
    };
    let value = search
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("allocfail="));
    if let Some(n) = value.and_then(|v| v.parse::<usize>().ok()) {
        REFUSE_FROM.store(n, Relaxed);
        tracing::warn!(refuse_from = n, "alloc: ?allocfail is set — any single allocation of at least this many bytes will fail (a test affordance)");
    }
}

/// The most [`in_use_bytes`] has been since the page loaded.
pub fn peak_in_use_bytes() -> usize {
    PEAK_IN_USE.load(Relaxed)
}

/// Bytes our code holds right now: every allocation not yet freed. Exact for
/// what goes through the allocator; static data and the stack are not in it.
pub fn in_use_bytes() -> usize {
    IN_USE.load(Relaxed)
}

/// How far this instance's linear memory has grown, in bytes.
pub fn grown_bytes() -> usize {
    core::arch::wasm32::memory_size(0) * 64 * 1024
}

/// The bytes this instance's memory can still grow by. Not the free space *inside* the heap,
/// which the allocator does not expose — so this is the conservative half of headroom.
pub fn growable_bytes() -> usize {
    MAX_MEMORY_BYTES.saturating_sub(grown_bytes())
}

/// For the shell's detector: the size of the last allocation that failed, 0 if none.
/// Safe to call after a trap: it reads one atomic and allocates nothing.
#[wasm_bindgen]
pub fn entity_alloc_failed_bytes() -> f64 {
    FAILED_BYTES.load(Relaxed) as f64
}

/// For the shell's detector: how many allocations have failed since start.
#[wasm_bindgen]
pub fn entity_alloc_failures() -> f64 {
    FAILURES.load(Relaxed) as f64
}

/// For the shell's detector: how far this instance's memory had grown. Scalars only, never a
/// `Vec`: after an OOM a call that allocates is a second trap.
#[wasm_bindgen]
pub fn entity_wasm_memory_grown_bytes() -> f64 {
    grown_bytes() as f64
}

/// For the shell's detector: the ceiling this binary was linked with.
#[wasm_bindgen]
pub fn entity_wasm_memory_max_bytes() -> f64 {
    MAX_MEMORY_BYTES as f64
}
