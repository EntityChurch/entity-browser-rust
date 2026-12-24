//! **The hold pass, and what it has found** (`B-257` I3) — the async half of
//! [`crate::domain::apps::install`], which decides.
//!
//! Two passes over one release, both composed of parts that ship:
//!
//! - [`survey`] — **reads only**: walks the index pages that are held
//!   (`DispatchHandle::content_load`), plans, and asks *is it held* of every
//!   member with an await (`closure_held_awaited`; the Worker arm answers no
//!   synchronous question). What a card or the details screen shows.
//! - [`hold`] — **fetches what is missing**, by hash, from the publisher's
//!   origin: the payload and every blob with `foreign_cache::ensure_content`
//!   (it walks each blob's chunks), every index page with
//!   `foreign_cache::ensure_content_entity`, following `next`. Each step on the
//!   window's own retry ladder. Then a [`survey`], so what is shown is what is
//!   held, never what the pass believes it fetched (`AP82`).
//!
//! ⭐ **App-wide, not the window's.** The results live here, by release hash,
//! so a pass started in one Apps window shows in another, and closing the
//! window does not lose a download in flight: the future holds a writer handle
//! and a dirty flag, nothing of the window's.
//!
//! ⚠ Session-only. A reload forgets the counts and the next window-open
//! surveys again; nothing durable is written here but the bytes themselves
//! (the adoption record is the window's, on the person's press).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use entity_hash::Hash;

use crate::adapters::entity::window_watch::DirtyFlag;
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::apps::datasets::DatasetIndex;
use crate::domain::apps::install::{census, plan, Census, PayloadWeight, Plan, Progress};
use crate::domain::apps::release::AppRelease;
use crate::adapters::entity::dispatch_ext::DispatchExt;

thread_local! {
    /// The last census of each release, by release hash.
    static CENSUS: RefCell<BTreeMap<Hash, Census>> = const { RefCell::new(BTreeMap::new()) };
    /// Releases a pass (survey or hold) is running for.
    static RUNNING: RefCell<BTreeSet<Hash>> = const { RefCell::new(BTreeSet::new()) };
    /// Releases a hold pass is running for — *downloading*, not just looking.
    static HOLDING: RefCell<BTreeSet<Hash>> = const { RefCell::new(BTreeSet::new()) };
    /// Each release's payload weight, once a pass has read its blob.
    static PAYLOAD: RefCell<BTreeMap<Hash, PayloadWeight>> = const { RefCell::new(BTreeMap::new()) };
    /// Bytes of the member a hold pass is fetching now, by release.
    static FLIGHT: RefCell<BTreeMap<Hash, u64>> = const { RefCell::new(BTreeMap::new()) };
    /// The dataset bytes each release declares, read off the release when a
    /// pass or a [`weigh`] starts — the whole before any census counts it.
    static DECLARED: RefCell<BTreeMap<Hash, u64>> = const { RefCell::new(BTreeMap::new()) };
    /// Releases whose payload a [`weigh`] has been started for, this session.
    static WEIGHED: RefCell<BTreeSet<Hash>> = const { RefCell::new(BTreeSet::new()) };
}

/// The payload's size, once a pass or a [`weigh`] has read its blob.
pub fn payload_bytes(release: &Hash) -> Option<u64> {
    PAYLOAD.with(|p| p.borrow().get(release).map(|w| w.bytes))
}

/// ⭐ **Learn how big `release`'s payload is, before anything is installed**
/// (`B-257` 12-02 (f): the details screen said *About 0 B* for every app that
/// declares no datasets, which is most of them, and the true size appeared only
/// once Install was pressed).
///
/// The size is in the payload's **blob entity** — the small index of its
/// chunks, the first thing [`hold`] fetches anyway — so this fetches that and
/// no chunk. Held already: read it, no network. Once per release per session;
/// a failure leaves the size unknown, and unknown is said as nothing.
pub fn weigh(
    writer: DispatchHandle,
    origin: Option<String>,
    payload: Hash,
    release_hash: Hash,
    window_id: crate::shell::windowing::window::WindowId,
    dirty: DirtyFlag,
) {
    if payload_bytes(&release_hash).is_some() || !WEIGHED.with(|w| w.borrow_mut().insert(release_hash)) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        let blob = match writer.content_load(&payload).await {
            Ok(Some(b)) => Some(b),
            _ => match origin {
                Some(origin) => {
                    let src = crate::shell::monitor::CountingSource::new(
                        crate::domain::content_site::http_poll::FetchBinSource,
                        crate::shell::monitor::window_note(Some(window_id)),
                    );
                    crate::domain::content_site::foreign_cache::ensure_content_entity(&src, &writer, &origin, &payload).await.ok()
                }
                None => None,
            },
        };
        let Some((bytes, _)) = blob.and_then(|b| crate::adapters::storage::blob::blob_layout(&b).ok()) else {
            tracing::info!(release = %release_hash.to_hex(), "install: the payload could not be weighed — its size stays unsaid");
            return;
        };
        // A hold that started meanwhile owns the weight now.
        if payload_bytes(&release_hash).is_none() {
            let held = writer.closure_held_awaited(&payload).await;
            set_payload(release_hash, PayloadWeight { bytes, held });
        }
        dirty.mark();
    });
}

/// ⭐ **What `release`'s install shows** — the census with the payload's size
/// and the member in flight (`domain::apps::install::progress`). `None` until a
/// census has landed or a hold has started.
pub fn progress_of(release: &Hash) -> Option<Progress> {
    let c = census_of(release);
    // Before any census, a hold in flight is still progress (`B-257` 12-02 (f)).
    if c.is_none() && !holding(release) {
        return None;
    }
    let payload = PAYLOAD.with(|p| p.borrow().get(release).copied());
    let flight = FLIGHT.with(|f| f.borrow().get(release).copied()).unwrap_or(0);
    let declared = DECLARED.with(|d| d.borrow().get(release).copied()).unwrap_or(0);
    Some(crate::domain::apps::install::progress(c.as_ref(), declared, payload, flight))
}

fn note_declared(release_hash: Hash, release: &AppRelease) {
    let d = plan(release, |_| None).declared_bytes.unwrap_or(0);
    DECLARED.with(|m| m.borrow_mut().insert(release_hash, d));
}

fn set_flight(release: Hash, bytes: Option<u64>) {
    FLIGHT.with(|f| match bytes {
        Some(b) => f.borrow_mut().insert(release, b),
        None => f.borrow_mut().remove(&release),
    });
}

fn set_payload(release: Hash, w: PayloadWeight) {
    PAYLOAD.with(|p| p.borrow_mut().insert(release, w));
}

/// The last census of `release`. `None` until a pass has counted once.
pub fn census_of(release: &Hash) -> Option<Census> {
    CENSUS.with(|c| c.borrow().get(release).cloned())
}

fn record(release: Hash, c: Census) {
    CENSUS.with(|m| m.borrow_mut().insert(release, c));
}

/// Is a hold pass downloading `release` now?
pub fn holding(release: &Hash) -> bool {
    HOLDING.with(|h| h.borrow().contains(release))
}

/// Every member of `release` is held — the question the launcher asks before
/// it runs a listed release in place of the installed one.
pub fn all_held(release: &Hash) -> bool {
    census_of(release).is_some_and(|c| c.all_held())
}

fn begin(release: Hash) -> bool {
    RUNNING.with(|r| r.borrow_mut().insert(release))
}

fn end(release: Hash) {
    RUNNING.with(|r| r.borrow_mut().remove(&release));
    HOLDING.with(|h| h.borrow_mut().remove(&release));
    set_flight(release, None);
}

/// Read the held index pages of `release`, in walk order, without fetching.
async fn held_pages(writer: &DispatchHandle, release: &AppRelease) -> BTreeMap<Hash, DatasetIndex> {
    let mut pages = BTreeMap::new();
    // Walk with the pure planner over what is held so far; each round reads the
    // pages the last one found unread, until a round finds nothing new.
    loop {
        let p = plan(release, |h| pages.get(h).cloned());
        let mut found = false;
        for h in &p.pages_unread {
            if let Ok(Some(e)) = writer.content_load(h).await {
                if let Ok(idx) = DatasetIndex::from_entity(&e) {
                    pages.insert(*h, idx);
                    found = true;
                }
            }
        }
        if !found {
            return pages;
        }
    }
}

/// Which members of `plan` are held, every question awaited.
async fn held_members(writer: &DispatchHandle, plan: &Plan) -> BTreeSet<Hash> {
    let mut held = BTreeSet::new();
    for m in plan.members() {
        // A page is an entity with no chunks; a blob (the payload, an entry)
        // is held with its whole chunk closure.
        let is_held = if plan.pages.contains(&m) {
            writer.content_held(&m).await.unwrap_or(false)
        } else {
            writer.closure_held_awaited(&m).await
        };
        if is_held {
            held.insert(m);
        }
    }
    held
}

async fn take_census(writer: &DispatchHandle, release: &AppRelease, release_hash: Hash) {
    let pages = held_pages(writer, release).await;
    let p = plan(release, |h| pages.get(h).cloned());
    let held = held_members(writer, &p).await;
    // The payload's size, when its blob entity is here to read: an app whose
    // payload is its only member has no other bytes to show progress in.
    if let Ok(Some(blob)) = writer.content_load(&release.payload).await {
        if let Ok((bytes, _)) = crate::adapters::storage::blob::blob_layout(&blob) {
            set_payload(release_hash, PayloadWeight { bytes, held: held.contains(&release.payload) });
        }
    }
    record(release_hash, census(&p, |h| held.contains(h)));
}

/// ⭐ **Survey `release`: what of its closure is held.** Reads only. Once at a
/// time per release; `dirty` is marked when the count lands.
pub fn survey(writer: DispatchHandle, release: AppRelease, release_hash: Hash, dirty: DirtyFlag) {
    if !begin(release_hash) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        take_census(&writer, &release, release_hash).await;
        end(release_hash);
        dirty.mark();
    });
}

/// ⭐ **Hold `release`: fetch every missing member from `origin`.** `None`
/// origin is the person's own (or a held-only) publisher: nothing to fetch, so
/// it surveys. Progress is a census after each blob; `dirty` is marked as it
/// moves. A member that gives up leaves the release *incomplete*, and the next
/// press or window-open asks again.
pub fn hold(
    writer: DispatchHandle,
    origin: Option<String>,
    release: AppRelease,
    release_hash: Hash,
    window_id: crate::shell::windowing::window::WindowId,
    dirty: DirtyFlag,
) {
    if !begin(release_hash) {
        return;
    }
    HOLDING.with(|h| h.borrow_mut().insert(release_hash));
    note_declared(release_hash, &release);
    wasm_bindgen_futures::spawn_local(async move {
        use crate::domain::content_site::foreign_cache;
        use crate::domain::content_site::http_poll::FetchBinSource;
        if let Some(origin) = origin {
            let src = crate::shell::monitor::CountingSource::new(FetchBinSource, crate::shell::monitor::window_note(Some(window_id)));
            // A member's fetch, on the window's ladder. `false` = gave up.
            async fn laddered<F, Fut>(what: &str, mut f: F) -> bool
            where
                F: FnMut() -> Fut,
                Fut: std::future::Future<Output = Result<(), crate::domain::content_site::http_poll::PollError>>,
            {
                let mut attempt = 0u32;
                loop {
                    attempt += 1;
                    match f().await {
                        Ok(()) => return true,
                        Err(e) => match super::ladder_step(&e, attempt) {
                            super::LadderStep::Retry { backoff_ms } => super::sleep_ms(backoff_ms as i32).await,
                            super::LadderStep::Withheld | super::LadderStep::Exhausted => {
                                tracing::warn!(member = %what, attempts = attempt, error = ?e, "install: a member gave up");
                                return false;
                            }
                        },
                    }
                }
            }
            // Progress, as each chunk lands: the bytes in flight, and a redraw
            // only when the shown whole percent moves, not once per chunk.
            let last = std::cell::Cell::new(u64::MAX);
            let flight = |member_is_payload: bool| {
                let dirty = dirty.clone();
                let last = &last;
                move |done: u64, total: u64| {
                    if member_is_payload {
                        set_payload(release_hash, PayloadWeight { bytes: total, held: false });
                    }
                    set_flight(release_hash, Some(done));
                    let pct = progress_of(&release_hash).map_or(0, |p| u64::from(p.percent));
                    if last.replace(pct) != pct {
                        dirty.mark();
                    }
                }
            };
            let payload = release.payload;
            let on_payload = flight(true);
            if laddered("payload", || foreign_cache::ensure_content_progress(&src, &writer, &origin, &payload, &on_payload)).await { // i18n-ignore — a log field
                PAYLOAD.with(|p| {
                    if let Some(w) = p.borrow_mut().get_mut(&release_hash) {
                        w.held = true;
                    }
                });
            }
            set_flight(release_hash, None);
            // Pages first, following `next` as each arrives, so the plan is
            // whole before the blobs are weighed.
            loop {
                let pages = held_pages(&writer, &release).await;
                let p = plan(&release, |h| pages.get(h).cloned());
                if p.complete() {
                    break;
                }
                let mut any = false;
                for h in p.pages_unread.clone() {
                    any |= laddered("index page", || async { // i18n-ignore — a log field
                        foreign_cache::ensure_content_entity(&src, &writer, &origin, &h).await.map(|_| ())
                    })
                    .await;
                }
                if !any {
                    break;
                }
            }
            let pages = held_pages(&writer, &release).await;
            let p = plan(&release, |h| pages.get(h).cloned());
            // Counted once, then each blob added as it lands: progress the
            // window can draw without re-asking about every member each time.
            let mut held = held_members(&writer, &p).await;
            record(release_hash, census(&p, |h| held.contains(h)));
            dirty.mark();
            for blob in p.blobs.keys().copied().collect::<Vec<_>>() {
                if held.contains(&blob) {
                    continue;
                }
                let on_blob = flight(false);
                let landed = laddered("dataset entry", || foreign_cache::ensure_content_progress(&src, &writer, &origin, &blob, &on_blob)).await; // i18n-ignore — a log field
                set_flight(release_hash, None);
                if landed {
                    held.insert(blob);
                    record(release_hash, census(&p, |h| held.contains(h)));
                    dirty.mark();
                }
            }
        }
        // What is shown is what is held, re-asked, never what the pass
        // believes it fetched.
        take_census(&writer, &release, release_hash).await;
        end(release_hash);
        tracing::info!(release = %release_hash.to_hex(), held = ?census_of(&release_hash).map(|c| c.percent()), "install: hold pass done");
        dirty.mark();
    });
}
