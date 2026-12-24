//! `kept_files` — a file an app handed the host, kept **privately**.
//!
//! An entity-app hands the host a file with `x-file` (`crate::domain::apps::app_files`): a
//! program the person ran inside the app produced it, or they moved it out of a
//! machine's floppy or home directory. Until 2026-09-14 the host made that file a
//! [`crate::domain::files::file_offer`] — a manifest under `app/entity-browser/offers/`, the
//! prefix connected peers list to see what they may pull. **Pulling a file out of
//! an app shared it**, and the person reporting it named the cost exactly: "I may
//! have private information I'm working on… and suddenly I'm accidentally
//! offering it."
//!
//! So a kept file is now:
//!
//! - **bytes** in our own `system/content`, in the [`NAMESPACE`] namespace — not
//!   the `files` namespace offers are ingested into. That records which act put
//!   them there; it is **not** an access boundary today (`system/content:get`
//!   serves by hash without consulting the namespace binding — see the
//!   `file_offer` reclaim test in `peers.rs`);
//! - **a manifest** of type [`KEPT_TYPE`] at
//!   `app/entity-browser/apps/{set}/files/{app}/{blob-hex}` — under the app's own
//!   directory, beside its workspace, where the entity tree shows it as the app's
//!   files. Same body as an offer manifest (name, size, blob, from, app), a
//!   different type, so a private file can never decode as an offer.
//!
//! Sharing one is a separate, deliberate act: File Transfer lists kept files and
//! offers **"Offer to peers"**, which runs the ordinary offer path on the bytes.
//!
//! **What "private" means here, stated so nobody reads it wider:** the file is
//! not *advertised* — no peer can discover it by listing our offers. Grants are
//! enforced on both arms (`B-163`), so a connected peer reads a path only when a
//! grant covers it (what a share grants is `share.rs`'s to say). Whether a
//! content hash alone fetches its bytes under enforcement is not established
//! here.

use crate::app_paths::{app_file_path, app_files_prefix, offer_path, APP_ID};
use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::file_offer::{self, FileOffer, OfferSource};
use crate::base::bytes::MAX_OFFER_BYTES;
use entity_hash::Hash;
use crate::adapters::entity::dispatch_ext::DispatchExt;

/// Entity type of a kept file's manifest — our namespace, not an offer's type.
pub const KEPT_TYPE: &str = "app/entity-browser/app-file";

/// The `system/content` namespace a kept file's bytes are ingested into.
pub const NAMESPACE: &str = "app-files";

/// Keep `raw`, which the app `source` handed over under `name`. Refuses over the
/// same ceiling an offer has (one number, [`MAX_OFFER_BYTES`]) before allocating.
pub async fn keep(
    dispatch: &DispatchHandle,
    name: &str,
    raw: &[u8],
    source: OfferSource,
) -> Result<FileOffer, String> {
    if raw.len() as u64 > MAX_OFFER_BYTES {
        return Err(file_offer::too_large_message(name, raw.len() as u64));
    }
    let local_pid = dispatch.local_peer_id();
    let blob = file_offer::ingest_into(dispatch, NAMESPACE, raw).await?;
    let file = FileOffer {
        name: name.to_string(),
        size: raw.len() as u64,
        blob: blob.content_hash,
        from: local_pid.clone(),
        source: Some(source),
    };
    write_manifest(dispatch, &file).await?;
    Ok(file)
}

async fn write_manifest(dispatch: &DispatchHandle, file: &FileOffer) -> Result<(), String> {
    let src = file.source.as_ref().ok_or("a kept file must name the app it came from")?;
    dispatch
        .put(
            app_file_path(APP_ID, &file.from, &src.set, &src.app, &file.id()),
            file_offer::manifest_entity_as(file, KEPT_TYPE)?,
        )
        .await
        .map_err(String::from)
}

/// The bytes of one of our kept files. Local: no peer, no connection.
pub async fn read_bytes(dispatch: &DispatchHandle, blob: &Hash) -> Result<Vec<u8>, String> {
    file_offer::read_own_in(dispatch, NAMESPACE, blob).await
}

/// Every file apps in any set have kept, from our own tree. The caller must
/// subscribe [`app_files_prefix`] for each set on the Worker arm. Sorted by app,
/// then name, so rows do not reshuffle as files arrive.
pub fn read_kept(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Vec<FileOffer> {
    let mut out = Vec::new();
    for set in crate::app_paths::APP_SETS {
        let prefix = app_files_prefix(APP_ID, peer_id, set);
        for entry in peers.tree_listing(peer_id, &prefix) {
            let Some(rest) = entry.path.strip_prefix(&prefix) else { continue };
            // exactly `{app}/{blob-hex}`
            if rest.split('/').count() != 2 || rest.ends_with('/') {
                continue;
            }
            if let Some(file) = peers
                .get_entity(peer_id, &entry.path)
                .and_then(|e| file_offer::decode_manifest_as(&e, KEPT_TYPE))
            {
                out.push(file);
            }
        }
    }
    out.sort_by(|a, b| {
        let app = |f: &FileOffer| f.source.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        app(a).cmp(&app(b)).then(a.name.cmp(&b.name)).then(a.blob.to_hex().cmp(&b.blob.to_hex()))
    });
    out
}

/// Take back what an earlier build shared on the person's behalf: every OFFER
/// that records an app as its source is made a kept file, then its offer manifest
/// is removed. Returns how many were moved.
///
/// Order matters, and it is the safe one: the kept copy is written and its bytes
/// re-read **before** the offer is removed, so a failure part-way leaves the file
/// still offered (visible, and retried next boot) rather than lost. An offer a
/// person made by hand has no source and is never touched — which is why
/// File Transfer's deliberate "Offer to peers" on a kept file offers it WITHOUT a
/// source: an offer naming an app is, by construction, one nobody chose to make.
pub async fn take_back_app_offers(
    dispatch: &DispatchHandle,
    writer: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    offers: Vec<FileOffer>,
) -> Result<usize, String> {
    let mut moved = 0;
    for offer in offers {
        let Some(source) = offer.source.clone() else { continue };
        let pid = dispatch.local_peer_id();
        let raw = file_offer::read_own_offer(dispatch, &offer.blob).await?;
        let kept = keep(dispatch, &offer.name, &raw, source).await?;
        if read_bytes(dispatch, &kept.blob).await? != raw {
            return Err(format!("the private copy of {} did not read back identically; left it offered", offer.name));
        }
        writer.remove_detached(offer_path(APP_ID, &pid, &offer.id()));
        moved += 1;
    }
    Ok(moved)
}

/// Move one kept file into the person's files, at `‹root›/‹output_dir›/‹app›/‹name›` — where
/// an app's output has landed since 2026-12-01 (b) ([`crate::domain::files::app_output`]). The
/// operator's decision, 2026-12-01 (e): *if it's yours, it's in My files*; *Kept by apps* empties
/// and is no longer drawn (`B-244`, `B-106` step 3).
///
/// Same order as [`take_back_app_offers`], and for the same reason: the copy is written and read
/// back byte for byte **before** the kept entry is removed, so a failure part-way leaves the file
/// where it was. **Safe to run twice:** if a crash came between the write and the remove, the next
/// pass finds the same bytes already under the name (or a ` (n)` of it) and only removes the kept
/// entry — never a second copy. The bytes stay in this device's content store either way.
#[allow(clippy::too_many_arguments)]
pub async fn move_to_app_output(
    dispatch: &DispatchHandle,
    writer: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    file: &FileOffer,
    root_label: &str,
    output_dir: &str,
    now_ms: u64,
) -> Result<String, String> {
    use crate::domain::files::{app_output, person_files};
    let src = file.source.as_ref().ok_or("a kept file must name the app it came from")?;
    let raw = read_bytes(dispatch, &file.blob).await?;
    let app_name = if src.name.is_empty() { &src.app } else { &src.name };
    let folder = person_files::ensure_root_folder(dispatch, root_label).await?;
    let me = dispatch.local_peer_id();
    let dir = app_output::app_dir(output_dir, app_name);
    let name = app_output::segment(&file.name, "file");
    // Already moved by a pass that did not get as far as the remove?
    let mut already = None;
    for n in 1..=999 {
        let rel = format!("{dir}/{}", app_output::numbered(&name, n));
        let Some(entity) = person_files::read_own_entity(dispatch, &person_files::file_path(&me, &folder, &rel)).await? else {
            break;
        };
        let Ok(record) = person_files::FileRecord::from_entity(&entity) else { continue };
        if record.size.is_none_or(|size| size == raw.len() as u64) && person_files::read_bytes(dispatch, &folder, &record).await.as_deref() == Ok(&raw[..]) {
            already = Some(rel);
            break;
        }
    }
    let rel = match already {
        Some(rel) => rel,
        None => {
            let placed = app_output::place(dispatch, root_label, output_dir, app_name, &file.name, &raw, None, now_ms).await?;
            if person_files::read_bytes(dispatch, &placed.folder, &placed.record).await? != raw {
                return Err(format!("the copy of {} in My files did not read back identically; left it in Kept by apps", file.name)); // i18n-ignore — log detail
            }
            placed.rel
        }
    };
    writer.remove_detached(app_file_path(APP_ID, &file.from, &src.set, &src.app, &file.id()));
    Ok(rel)
}

/// The reconciler that runs [`move_to_app_output`] over everything in *Kept by apps*, beside
/// [`TakeBack`] (which feeds it: an app's old offer becomes a kept file, then moves here). A
/// reconcile, not a boot step, for `TakeBack`'s reason — the Worker mirror seeds asynchronously.
pub struct MoveOut {
    watch: crate::adapters::entity::window_watch::WindowWatch,
    peer_id: String,
    busy: std::rc::Rc<std::cell::Cell<bool>>,
}

impl MoveOut {
    pub fn new(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Self {
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        for set in crate::app_paths::APP_SETS {
            peers.watch_prefix(&mut watch, peer_id, app_files_prefix(APP_ID, peer_id, set));
        }
        Self { watch, peer_id: peer_id.to_string(), busy: Default::default() }
    }

    /// One atomic check unless a kept-files prefix changed.
    pub fn sync(&mut self, peers: &crate::adapters::entity::peers::Peers) {
        if self.busy.get() || !self.watch.take_dirty() {
            return;
        }
        let kept = read_kept(peers, &self.peer_id);
        if kept.is_empty() {
            return;
        }
        let (Some(dispatch), Some(writer)) =
            (peers.dispatch_handle(&self.peer_id), peers.dispatch_handle(&self.peer_id))
        else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        {
            let busy = self.busy.clone();
            let flag = self.watch.flag();
            busy.set(true);
            wasm_bindgen_futures::spawn_local(async move {
                let root = crate::i18n::t("files.place_hub", &[]);
                let dir = crate::i18n::t("files.app_output", &[]);
                let mut failed = false;
                for file in &kept {
                    match move_to_app_output(&dispatch, &writer, file, &root, &dir, js_sys::Date::now() as u64).await {
                        Ok(rel) => tracing::info!(name = %file.name, to = %rel, "kept files: moved into My files"),
                        Err(e) => {
                            failed = true;
                            tracing::warn!(name = %file.name, error = %e, "kept files: could not move into My files; left where it is and retried");
                        }
                    }
                }
                if failed {
                    // `TakeBack`'s pause: a pass that keeps failing must not re-run every tick.
                    crate::adapters::entity::dispatch_handle::delay_ms(5_000).await;
                }
                busy.set(false);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (dispatch, writer, kept);
    }
}

/// The per-frame reconciler that runs [`take_back_app_offers`]: watches our
/// offers prefix and, whenever it holds an offer that names an app, moves it to a
/// kept file. A reconcile rather than a one-shot boot step for the reason
/// `share::ShareSync` gives — the Worker mirror seeds asynchronously, so "no app
/// offers" on the first frame is not an answer — and because it also catches any
/// future path that writes one.
pub struct TakeBack {
    watch: crate::adapters::entity::window_watch::WindowWatch,
    peer_id: String,
    busy: std::rc::Rc<std::cell::Cell<bool>>,
}

impl TakeBack {
    pub fn new(peers: &crate::adapters::entity::peers::Peers, peer_id: &str) -> Self {
        let mut watch = crate::adapters::entity::window_watch::WindowWatch::new();
        peers.watch_prefix(&mut watch, peer_id, crate::app_paths::offers_prefix(APP_ID, peer_id));
        Self { watch, peer_id: peer_id.to_string(), busy: Default::default() }
    }

    /// One atomic check unless the offers prefix changed.
    pub fn sync(&mut self, peers: &crate::adapters::entity::peers::Peers) {
        if self.busy.get() || !self.watch.take_dirty() {
            return;
        }
        let offers: Vec<FileOffer> = file_offer::read_own_offers(peers, &self.peer_id)
            .into_iter()
            .filter(|o| o.source.is_some())
            .collect();
        if offers.is_empty() {
            return;
        }
        let (Some(dispatch), Some(writer)) =
            (peers.dispatch_handle(&self.peer_id), peers.dispatch_handle(&self.peer_id))
        else {
            return;
        };
        let names: Vec<String> = offers.iter().map(|o| o.name.clone()).collect();
        tracing::warn!(peer = %self.peer_id, files = ?names,
            "kept files: an app's file was OFFERED to peers (an earlier build did this) — taking it back to private");
        #[cfg(target_arch = "wasm32")]
        {
            let busy = self.busy.clone();
            let flag = self.watch.flag();
            busy.set(true);
            wasm_bindgen_futures::spawn_local(async move {
                match take_back_app_offers(&dispatch, &writer, offers).await {
                    Ok(n) => tracing::info!(moved = n, "kept files: app files taken back from the offers list"),
                    Err(e) => {
                        tracing::warn!(error = %e, "kept files: could not take an app file back; it stays offered and is retried");
                        // Pause before the retry, as `ShareSync` does: without it a pass that keeps
                        // failing re-runs on every tick (and, since the duty clock, in a hidden tab).
                        crate::adapters::entity::dispatch_handle::delay_ms(5_000).await;
                    }
                }
                busy.set(false);
                flag.mark();
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (dispatch, writer, offers);
    }
}
