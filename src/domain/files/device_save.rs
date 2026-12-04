//! **Save a file to this device**: the folder loop's closure walk, into a browser
//! download. App-side and wasm-only, because the walk is portable
//! (`file_offer::walk_closure_into`, leaving for `files-host`) and the download
//! is the browser's (`adapters::entity::ops::download`).

/// ⭐ **Save a held or pulled file to this device without holding it whole**
/// (`B-153` P3b-2): the closure is walked a batch at a time into a download's
/// parts, which live in the browser, and the download starts only if every
/// chunk checked out. Returns the bytes saved. Here, not in `file_offer`: the
/// walk is the folder loop's (portable), the download is the browser's.
#[cfg(target_arch = "wasm32")]
pub async fn save_to_device<P: Fn(usize, usize)>(
    dispatch: &crate::adapters::entity::dispatch_handle::DispatchHandle,
    holder: crate::domain::files::file_offer::Holder<'_>,
    namespace: &str,
    blob: &entity_hash::Hash,
    filename: &str,
    progress: P,
) -> Result<u64, String> {
    let mut parts = crate::adapters::entity::ops::download::Parts::new();
    let n = crate::domain::files::file_offer::walk_closure_into(dispatch, holder, namespace, blob, progress, |payload| parts.push(payload)).await?;
    parts.save(filename)?;
    Ok(n)
}
