//! **Where an app's output goes when the app did not ask the person where** (`B-244`).
//!
//! An app on the `x-files` contract hands its output over with `x-file` and no
//! place: entity-apps' SDK reaches it from `Entity.Export.device`, i.e. the app
//! meant *give this to the person*. Until 2026-12-01 we kept it in a private
//! place of our own (*Kept by apps*, [`crate::domain::files::kept_files`]) that
//! nobody could tell apart from their files, and whose files could not be
//! opened, moved or renamed — the operator downloaded them and uploaded them
//! back to get at them.
//!
//! ⭐ **The operator's rule, 2026-12-01: output with no place lands in the
//! person's files, in a folder made the first time an app needs one** —
//! `‹My files›/App output/‹app›/‹name›`. Ordinary files from then on: open,
//! Open with, move, rename, share. *No default folders* (entity-apps
//! `SURFACE` §6) is kept in the sense it was written: nothing is seeded;
//! *App output* exists only once an app put something there.
//!
//! ⚠ **A new file never replaces one** (HOST-FILES §7's rule for saves, applied
//! here): a name already there gets ` (2)`, ` (3)`, … before its ending.
//!
//! The files already in *Kept by apps* move here too (operator, 2026-12-01 (e):
//! *if it's yours, it's in My files*): `kept_files::MoveOut`, a peer duty.

use crate::adapters::entity::dispatch_handle::DispatchHandle;
use crate::domain::files::person_files::{self, FileRecord};

/// How many ` (n)` names are tried before the write is refused.
const MAX_SUFFIX: u32 = 999;

/// Where one output landed.
#[derive(Debug, Clone)]
pub struct Placed {
    pub folder: String,
    /// Inside `folder`: `App output/‹app›/‹name›`.
    pub rel: String,
    pub record: FileRecord,
}

/// One path segment from a display name: separators and control characters
/// become spaces, runs of space collapse, and a name that would be `.`/`..` or
/// empty becomes `fallback`. Never longer than 120 characters.
pub fn segment(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() { ' ' } else { c })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = joined.chars().take(120).collect();
    let cut = cut.trim().to_string();
    if cut.is_empty() || cut == "." || cut == ".." {
        fallback.to_string()
    } else {
        cut
    }
}

/// `dir/‹app›` — the app's output directory inside the root folder.
pub fn app_dir(output_dir: &str, app_name: &str) -> String {
    format!("{}/{}", segment(output_dir, "App output"), segment(app_name, "App"))
}

/// The `n`th name to try for `name`: `name` itself, then `stem (2).ext`, …
/// A leading dot is part of the stem (`.env` → `.env (2)`).
pub fn numbered(name: &str, n: u32) -> String {
    if n <= 1 {
        return name.to_string();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({n})"),
    }
}

/// Put `raw` in the person's files at `‹root›/‹output_dir›/‹app_name›/‹name›`,
/// making the root (as Files' first upload does) if this profile has none.
/// `root_label` names the root only when it is made; `output_dir` is the
/// localized *App output*.
#[allow(clippy::too_many_arguments)]
pub async fn place(
    dispatch: &DispatchHandle,
    root_label: &str,
    output_dir: &str,
    app_name: &str,
    name: &str,
    raw: &[u8],
    media_type: Option<String>,
    now_ms: u64,
) -> Result<Placed, String> {
    let folder = person_files::ensure_root_folder(dispatch, root_label).await?;
    let me = dispatch.local_peer_id();
    let dir = app_dir(output_dir, app_name);
    let name = segment(name, "file");
    let mut rel = None;
    for n in 1..=MAX_SUFFIX {
        let candidate = format!("{dir}/{}", numbered(&name, n));
        let path = person_files::file_path(&me, &folder, &candidate);
        // ⛔ Reserved before the read: two outputs of one name arriving
        // together (a batch) would both read *absent* and the second write
        // would replace the first.
        if !reserve(&path) {
            continue;
        }
        // Awaited (`AP41`): a synchronous read can answer *absent* from a
        // mirror that has not seen the file, and the write would replace it.
        match person_files::read_own_entity(dispatch, &path).await {
            Ok(None) => {
                rel = Some((candidate, path));
                break;
            }
            Ok(Some(_)) => release(&path),
            Err(why) => {
                release(&path);
                return Err(why);
            }
        }
    }
    let (rel, path) = rel.ok_or_else(|| format!("{MAX_SUFFIX} files named {name} already in {dir}"))?; // i18n-ignore — log detail
    let record = person_files::place_bytes(dispatch, &folder, &rel, raw, media_type, Some(now_ms), None).await;
    release(&path);
    Ok(Placed { folder, rel, record: record? })
}

/// Paths an output is being written to right now, in this process.
static RESERVED: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);

/// `false` when another output already holds `path`.
fn reserve(path: &str) -> bool {
    RESERVED.lock().unwrap().get_or_insert_with(Default::default).insert(path.to_string())
}

fn release(path: &str) {
    if let Some(set) = RESERVED.lock().unwrap().as_mut() {
        set.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_one_segment() {
        assert_eq!(segment("Doc Converter", "App"), "Doc Converter");
        assert_eq!(segment("a/b\\c", "App"), "a b c");
        assert_eq!(segment("  two   spaces\n", "App"), "two spaces");
        assert_eq!(segment("..", "App"), "App");
        assert_eq!(segment("", "file"), "file");
        assert_eq!(segment(&"x".repeat(300), "App").chars().count(), 120);
        // What the convention's path check accepts.
        assert!(crate::domain::apps::app_fs::valid_rel(&app_dir("App output", "../../etc")));
    }

    #[test]
    fn a_reserved_path_is_not_handed_out_twice() {
        assert!(reserve("/p/files/f/App output/X/a.txt"));
        assert!(!reserve("/p/files/f/App output/X/a.txt"), "two outputs of one name would both write it");
        release("/p/files/f/App output/X/a.txt");
        assert!(reserve("/p/files/f/App output/X/a.txt"), "a released path is free again");
        release("/p/files/f/App output/X/a.txt");
    }

    #[test]
    fn a_second_file_of_one_name_is_numbered_before_its_ending() {
        assert_eq!(numbered("report.pdf", 1), "report.pdf");
        assert_eq!(numbered("report.pdf", 2), "report (2).pdf");
        assert_eq!(numbered("archive.tar.gz", 3), "archive.tar (3).gz");
        assert_eq!(numbered("README", 2), "README (2)");
        assert_eq!(numbered(".env", 2), ".env (2)");
    }
}
