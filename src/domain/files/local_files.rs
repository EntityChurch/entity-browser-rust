//! **The file/folder nouns, named once** — this host's single spelling of
//! `DOMAIN-LOCAL-FILES`' vocabulary (`B-75` increment 1).
//!
//! ## Why this module exists
//!
//! `entity-local-files`' type tags and `*Data` records are **pure data** and
//! compile for wasm32 since core-rust `10170b7` (`K-12`). Until then the whole
//! crate sat behind a crate-level `#![cfg(not(target_arch = "wasm32"))]`
//! **together with** its `std::fs` and `notify` halves — so a browser host
//! could not speak `local/files`' nouns at all, and grew **five parallel file
//! models** instead ([`crate::domain::files::user_files`], [`crate::domain::files::kept_files`],
//! [`crate::domain::apps::app_files`], [`crate::domain::files::file_offer`], `apps::workspace`). That census
//! is `ROUTING-2026-11-04-e` §2; the convergence onto one model is `B-83`.
//!
//! ⇒ **This module is the falsifier for that whole lane.** If a `local/files`
//! tag cannot be spelled and a record cannot be built on this target, `B-83` is
//! wrong and the convergence has to be designed differently —
//! [`the_file_and_folder_nouns_are_spellable_on_this_target`](tests) is the
//! test that answers it, and it builds and decodes real entities rather than
//! asserting that a constant is a string.
//!
//! ## What is ours and what is theirs
//!
//! **Theirs, re-exported, never restated:** the eight `TYPE_*` tags and the
//! eight `*Data` records. A tag is a wire fact owned by the spec and the seat
//! that implements it; a second spelling here is `C15` drift with another
//! implementation on the far end of it.
//!
//! **Ours, because the crate cannot give it to us on this target:**
//! [`HANDLER`] and [`SHARE_PREFIX`] — see each one's note.
//!
//! ⛔ **What this module is NOT.** It is not a file *store*, it is not a
//! permission boundary, and it decides nothing about who may read anything.
//! *Privacy is not a type, a namespace or a prefix* — the folder is a place and
//! the grant is the authority (`B-9`, `AP57`). A later reader looking for the
//! VFS itself wants `B-83`'s work over `apps::workspace`'s record, not this.

/// The `local/files` handler name — what goes after `entity://{peer}/` when
/// this host executes against a peer that mounts a real directory.
///
/// ✅ **THEIRS now, re-exported** (`K-16`, committed upstream, verified here at
/// `35a098b`: `HANDLER_PATTERN` moved to `types.rs` and the crate root's
/// `pub use types::{…}` carries **no `cfg`**, so it is reachable on wasm32).
///
/// ⏳ It was ours for one release, and only because theirs was out of reach:
/// the constant lived in the native-only `handler.rs` beside `CONFIG_PATH_PREFIX`
/// (which genuinely *is* the handler's business), so a wasm32 consumer could not
/// name it. A one-line move on their side, routed as `K-16`, and taken.
///
/// ⭐ **The interim's gate did its job and is now redundant by construction.**
/// `our_handler_name_is_the_crates_handler_name` compared the two strings on
/// native so a divergence failed a test here rather than a remote peer answering
/// `unknown handler` to a browser nobody is watching. With one expression there
/// is nothing left to diverge, which is the only honest reason to delete a gate.
pub use entity_local_files::HANDLER_PATTERN as HANDLER;

/// The subtree a native peer mounts for *the files it offers to peers*, as the
/// desktop backend and the cross-impl rigs spell it.
///
/// ⚠ **A deployment convention, not a spec noun** — `DOMAIN-LOCAL-FILES` says
/// nothing about `shared`; it is the path *our* backend mounts and the one the
/// browse surface walks, so it is ours to name and ours to keep in one place.
///
/// ⭐ **It was in TWO places with the same value** when this module was written
/// (`views::file_transfer::model` and `views::system_overview::model`), which is
/// exactly the shape that lets one move and the other not. Both now re-export
/// this.
///
/// ⛔ **This is NOT the authoritative one, and it cannot be.** The backend's
/// `src-tauri/src/lib.rs` const is the path really mounted, and `src-tauri` is
/// workspace-excluded, so no compilation ever holds the two together. ✅ `B-89`:
/// `tools/share-prefix-check.py`, in `make lint`, compares this const, that
/// one, and the `local/files/shared/*` resource scope in
/// `src-tauri/src/manager_grant.rs` — the grant that *authorizes* the read, and
/// the third place a mount move would have to reach. A mount that moved without
/// it is a backend serving a subtree nobody is granted; a browser that did not
/// follow walks a prefix that no longer exists, and the symptom is an empty
/// folder listing on a paired phone with every gate green.
pub const SHARE_PREFIX: &str = "local/files/shared/";

/// The handler URI for a peer that serves files — `entity://{peer}/local/files`.
///
/// One expression, because the two halves of a file transfer have to meet on
/// the byte: the browser builds this string and a native peer's handler pattern
/// has to match it.
pub fn handler_uri(peer_id: &str) -> String {
    format!("entity://{peer_id}/{HANDLER}")
}

/// A path inside the offered share — `local/files/shared/{name}`.
///
/// ⚠ Takes the name as given and does **not** validate it. A path a peer will
/// act on is checked where it is received, not where it is formatted; a
/// formatter that silently rewrote a caller's name would be the normalization
/// `app_reach::normalize_origin`'s doc refuses for the same reason.
#[cfg(test)]
pub fn share_path(name: &str) -> String {
    format!("{SHARE_PREFIX}{name}")
}

// ── the vocabulary, theirs ───────────────────────────────────────────────────

pub use entity_local_files::{DirectoryData, DirectoryEntryData};
#[cfg(test)]
pub use entity_local_files::{FileData, TYPE_DIRECTORY};
// The rest of the type tags are read only by the tests that pin the vocabulary.
#[cfg(test)]
pub use entity_local_files::{
    TYPE_DELETED, TYPE_DIRECTORY_ENTRY, TYPE_FILE, TYPE_ROOT_CONFIG, TYPE_WATCHER_CONFIG,
    TYPE_WATCH_REQUEST, TYPE_WRITE_REQUEST,
};

// ── the READ half — ✅ `K-15` LANDED, and what stayed is a POLICY not a decoder ─
//
// ⭐⭐ **The finding that earned `K-15`, kept because it is the reusable part.**
// Writing `B-75` increment 1 showed the vocabulary was **write-only for exactly
// the nouns a reader needs**:
//
// | record | `to_entity` | decoder, before `K-15` |
// |---|---|---|
// | `FileData` · `DirectoryData` · `DeletedData` | ✅ | ⛔ **none** |
// | `DirectoryEntryData` | (private `directory_entry_to_value`) | ⛔ **none** |
// | `RootConfigData` | ✅ | ✅ `from_entity` |
// | `WriteRequestData` · `WatchRequestData` | — | ✅ `from_params` |
//
// **The direction was the native HANDLER's, and it is the exact mirror of what a
// browser is.** A handler *writes* file and directory entities and *reads*
// configs and requests; a browser replica reads the file and directory entities
// somebody else's handler wrote — so the three records with no decoder were the
// three a replica needs most. (`K-13`'s shape one domain over, which is why it
// was routed rather than worked around.)
//
// ✅ **`K-15` is committed upstream and verified here at `35a098b`:**
// `FileData`/`DirectoryData`/`DeletedData::from_entity`,
// `DirectoryEntryData::from_value`/`to_value`, `decode_hash_record` and
// `value_to_u64` are `pub` on every target. ⇒ **our interim decoders are
// deleted** — `read_file` is now `FileData::from_entity`, and the row decode is
// `DirectoryEntryData::from_value`. Two expressions of one decoding was `C15`
// drift with another implementation's bytes on the far end of it.
//
// ⛔⛔ **One thing did NOT go, and it is the half worth reading: their
// `DirectoryData::from_entity` is ALL-OR-NOTHING on `children`.** It collects
// `DirectoryEntryData::from_value` into a `Result`, so **one malformed row makes
// the whole directory an `Err`** — and a browser showing a person their files
// then has an empty listing where it could have shown every other row. That is
// the opposite of this repo's standing rule (`apps::format::decode_bundle_names`,
// and `B-69`'s *one publisher's broken manifest costs that app, never the list*).
//
// ⇒ **the split is: the field-level DECODE is theirs, the failure POLICY is
// ours.** [`read_directory_body`] calls their row decoder and drops a row that
// does not decode, at a visible `.ok()`. ⚠ **Do not "simplify" this into
// `DirectoryData::from_entity`** — it is not the same function, and the
// difference is invisible until somebody's folder is empty. Routed to them as a
// finding; whichever way they rule, the policy belongs to the surface that has a
// person in front of it.

/// Read a `local/files/file` entity (§2.1) — **theirs**
/// ([`FileData::from_entity`], `K-15`).
///
/// ⭐ Strictly better than the interim this replaced: `path`, `size` and
/// `content` are **required**, where ours defaulted the first two. A file row
/// with no `path` and `size: 0` is a nameless empty file in a listing, which is
/// a worse answer than an error — and the strictness is the spec's, not a choice
/// either of us made.
#[cfg(test)]
pub fn read_file(entity: &entity_entity::Entity) -> Result<FileData, String> {
    FileData::from_entity(entity)
}

/// Read a `local/files/directory` entity (§2.2), children included.
///
/// ⚠ **Not [`DirectoryData::from_entity`]** — see the block above: theirs fails
/// the whole listing on one bad row. The type check is the same; the `children`
/// policy is not.
#[cfg(test)]
pub fn read_directory(entity: &entity_entity::Entity) -> Result<DirectoryData, String> {
    if entity.entity_type != TYPE_DIRECTORY {
        return Err(format!("not a {TYPE_DIRECTORY}: {}", entity.entity_type));
    }
    read_directory_body(&entity.data)
}

/// The same decode over a `result`'s raw bytes, where there is **no type tag to
/// check**.
///
/// ⚠ **Separate on purpose, not as a convenience.** A handler `result` arrives
/// as a body whose type the caller inferred from the verb it sent
/// (`views::file_transfer::mod`'s `list`), so there is nothing to compare
/// `TYPE_DIRECTORY` against — and a reader that *pretended* to check would be
/// the worse of the two options. The entity-shaped [`read_directory`] is what
/// anything reading from the tree should use.
///
/// ⛔ **The row decode is `DirectoryEntryData::from_value` (theirs, `K-15`); the
/// DROP is ours.** One malformed row costs that row, never the listing.
pub fn read_directory_body(data: &[u8]) -> Result<DirectoryData, String> {
    use entity_ecf::ValueExt;
    let v: ciborium::Value =
        ciborium::from_reader(data).map_err(|e| format!("cbor: {e}"))?;
    // ⛔ A malformed child is DROPPED, not fatal: a directory listing with one
    // unreadable row still shows a person the other rows, and the alternative
    // is an empty folder that looks like an empty folder. The `.ok()` IS the
    // policy — it is the one line that differs from `DirectoryData::from_entity`.
    let children = v
        .get("children")
        .and_then(|c| c.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|row| DirectoryEntryData::from_value(row).ok())
        .collect();
    Ok(DirectoryData {
        path: v.get("path").and_then(|x| x.as_text().map(String::from)).unwrap_or_default(),
        children,
        modified_at: v.get("modified_at").and_then(u64_of),
    })
}

/// `value_to_u64`, **theirs** (`K-15`) — a one-line alias kept only so the two
/// body-level reads in [`read_directory_body`] stay short.
///
/// ⚠ **Reached through `::types::`, not the crate root.** `K-15` made
/// `value_to_u64` and `decode_hash_record` `pub`, but the root's
/// `pub use types::{…}` lists the records and the tags and **not the two free
/// functions** — so `entity_local_files::value_to_u64` does not resolve and
/// `entity_local_files::types::value_to_u64` does. Not a defect (`pub mod types`
/// is public and uncfg'd), and worth the sentence because the obvious path fails
/// to compile and reads like the promotion did not land.
///
/// ⏳ What is still ours is only the **field spelling** for `path` and
/// `modified_at` at body level: their `required_text` / `optional_u64` wrappers
/// are private, and a `result` body has no entity to hand `from_entity`. The
/// grep is `read_directory_body`.
fn u64_of(v: &ciborium::Value) -> Option<u64> {
    entity_local_files::types::value_to_u64(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⭐⭐ **The falsifier for the whole files lane** (`B-75` increment 1).
    ///
    /// Not *"is this constant a string"* — **can this target build a
    /// `local/files` entity and read it back.** If this fails, `K-12` did not
    /// land the way we measured it and `B-83`'s plan to put the spec's nouns
    /// over `apps::workspace`'s record is wrong at the foundation.
    ///
    /// ⚠ **This runs on native and is therefore only half the evidence.** The
    /// other half is `make wasm`, which builds this crate for wasm32 and is
    /// where a native import in the vocabulary half would surface. Both are
    /// required: a green `make test` says the records work, not that they
    /// compile for a browser.
    #[test]
    fn the_file_and_folder_nouns_are_spellable_on_this_target() {
        use entity_hash::Hash;

        // §2.1 — a file. `content` is the blob hash, which is also the value
        // arch pinned as a release's `expected_content` (`A-100`) and the value
        // `apps::workspace` already uses as its `version`. Three documents
        // converged on it independently; this is the one record that carries it.
        let blob = Hash::sha256_over_bytes(b"the bytes of a file");
        let file = FileData {
            path: "notes/today.md".into(),
            size: 19,
            modified_at: Some(1_762_300_000),
            content: blob,
            media_type: Some("text/markdown".into()),
            written: false,
        };
        let entity = file.to_entity().expect("a file entity builds on this target");
        assert_eq!(entity.entity_type, TYPE_FILE);

        let back = read_file(&entity).expect("and reads back");
        assert_eq!(back.path, "notes/today.md");
        assert_eq!(back.size, 19);
        assert_eq!(back.content, blob, "the blob hash is the identity of the bytes");
        assert_eq!(back.media_type.as_deref(), Some("text/markdown"));

        // §2.2 — a directory with children, which is the noun the Files window
        // has no equivalent of today (five `Place` chips over a FLAT row list,
        // `B-83`). **This is the record the convergence hangs off.**
        let dir = DirectoryData {
            path: "notes".into(),
            children: vec![DirectoryEntryData {
                name: "today.md".into(),
                entity_path: "notes/today.md".into(),
                entry_type: "file".into(),
                size: Some(19),
                modified_at: None,
            }],
            modified_at: None,
        };
        let dir_entity = dir.to_entity().expect("a directory entity builds");
        assert_eq!(dir_entity.entity_type, TYPE_DIRECTORY);
        let dir_back = read_directory(&dir_entity).expect("reads back");
        assert_eq!(dir_back.path, "notes");
        assert_eq!(dir_back.children.len(), 1, "the nesting did not survive");
        assert_eq!(dir_back.children[0].name, "today.md");
        assert_eq!(dir_back.children[0].entity_path, "notes/today.md");

        // …and every tag is distinct and spelled under the domain, so a reader
        // keying on a prefix cannot confuse one for another.
        let tags = [
            TYPE_FILE,
            TYPE_DIRECTORY,
            TYPE_DIRECTORY_ENTRY,
            TYPE_DELETED,
            TYPE_ROOT_CONFIG,
            TYPE_WATCHER_CONFIG,
            TYPE_WRITE_REQUEST,
            TYPE_WATCH_REQUEST,
        ];
        for tag in tags {
            assert!(tag.starts_with("local/files"), "{tag} is not under the domain");
        }
        let mut dedup = tags.to_vec();
        dedup.sort_unstable();
        dedup.dedup();
        assert_eq!(dedup.len(), tags.len(), "two tags are the same string: {tags:?}");
    }

    /// ⭐ **The round trip through their encoder — KEPT after `K-15` retired the
    /// interim decoders, and the reason it is kept is the interesting part.**
    ///
    /// As a *drift* gate it is now redundant: both halves are one crate's code,
    /// so a renamed field moves encoder and decoder together and nothing here
    /// could see it. ⛔ **What it still covers is the OPTIONAL-FIELD CONTRACT**,
    /// which is a wire fact and not an implementation detail: their encoder omits
    /// `media_type` and `written` rather than writing null/false, and omits
    /// `children` entirely for an empty directory. A decoder that required any of
    /// those keys reports every bare file and every empty folder as malformed —
    /// and **one of those three (`children`) is still decoded by US**
    /// ([`read_directory_body`]), so this is live coverage, not nostalgia.
    ///
    /// ⚠ **Renamed from `our_interim_decoders_round_trip_through_their_encoder`**:
    /// a test whose name claims to gate something that no longer exists is how a
    /// suite starts lying about its own coverage.
    #[test]
    fn their_encoder_omits_absent_optionals_and_our_reads_tolerate_it() {
        use entity_hash::Hash;

        // A file with every optional field ABSENT — the case a hand-written
        // decoder gets wrong, because `written` and `media_type` are omitted
        // rather than written false/null by their encoder.
        let bare = FileData {
            path: "a".into(),
            size: 0,
            modified_at: None,
            content: Hash::sha256_over_bytes(b""),
            media_type: None,
            written: false,
        };
        let back = read_file(&bare.to_entity().unwrap()).expect("a bare file reads");
        assert_eq!(back.modified_at, None);
        assert_eq!(back.media_type, None);
        assert!(!back.written, "an omitted `written` key read as true");
        assert_eq!(back.size, 0);

        // …and with every optional field PRESENT, including `written: true`,
        // which their encoder emits only in that case.
        let full = FileData {
            path: "b".into(),
            size: u64::from(u32::MAX),
            modified_at: Some(7),
            content: Hash::sha256_over_bytes(b"x"),
            media_type: Some("application/octet-stream".into()),
            written: true,
        };
        let back = read_file(&full.to_entity().unwrap()).expect("a full file reads");
        assert!(back.written, "`written: true` was lost");
        assert_eq!(back.size, u64::from(u32::MAX), "a large size was truncated");
        assert_eq!(back.modified_at, Some(7));

        // An empty directory: their encoder omits `children` entirely, so a
        // decoder that required the key would report every empty folder as
        // malformed.
        let empty = DirectoryData { path: "d".into(), children: vec![], modified_at: None };
        let back = read_directory(&empty.to_entity().unwrap()).expect("an empty directory reads");
        assert!(back.children.is_empty());
        assert_eq!(back.path, "d");

        // A listing with a mix of rows, order preserved — a folder whose rows
        // reorder on every read is a folder a person cannot click in.
        let listing = DirectoryData {
            path: "d".into(),
            children: vec![
                DirectoryEntryData {
                    name: "sub".into(),
                    entity_path: "d/sub".into(),
                    entry_type: "directory".into(),
                    size: None,
                    modified_at: Some(1),
                },
                DirectoryEntryData {
                    name: "f.txt".into(),
                    entity_path: "d/f.txt".into(),
                    entry_type: "file".into(),
                    size: Some(3),
                    modified_at: None,
                },
            ],
            modified_at: Some(2),
        };
        let back = read_directory(&listing.to_entity().unwrap()).expect("reads");
        let names: Vec<&str> = back.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["sub", "f.txt"], "the listing order moved");
        assert_eq!(back.children[0].entry_type, "directory");
        assert_eq!(back.children[0].size, None);
        assert_eq!(back.children[1].size, Some(3));
        assert_eq!(back.modified_at, Some(2));
    }

    /// ⛔ **A wrong type is a refusal, not a default.** Reading a directory as
    /// a file would otherwise produce a `FileData` with an empty path and a
    /// zero size — a plausible-looking record for an entity that is not one,
    /// which is how a decoder ends up showing a person a file that does not
    /// exist.
    #[test]
    fn reading_the_wrong_type_refuses_and_names_what_it_got() {
        let dir = DirectoryData { path: "d".into(), children: vec![], modified_at: None }
            .to_entity()
            .unwrap();
        let err = read_file(&dir).expect_err("a directory is not a file");
        assert!(err.contains(TYPE_FILE) && err.contains(TYPE_DIRECTORY), "{err}");

        let file = FileData {
            path: "a".into(),
            size: 0,
            modified_at: None,
            content: entity_hash::Hash::sha256_over_bytes(b""),
            media_type: None,
            written: false,
        }
        .to_entity()
        .unwrap();
        let err = read_directory(&file).expect_err("a file is not a directory");
        assert!(err.contains(TYPE_DIRECTORY), "{err}");
    }

    /// A row with no `name` or no `entity_path` is **dropped**, and the rest of
    /// the listing survives — a folder with one bad row still opens.
    #[test]
    fn an_unaddressable_row_is_dropped_and_the_listing_still_reads() {
        use entity_ecf::text;
        // Hand-built, because their encoder cannot produce a row this broken.
        let data = entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![
            (text("path"), text("d")),
            (
                text("children"),
                entity_ecf::Value::Array(vec![
                    // no `name`
                    entity_ecf::Value::Map(vec![(text("entity_path"), text("d/x"))]),
                    // no `entity_path`
                    entity_ecf::Value::Map(vec![(text("name"), text("y"))]),
                    // fine
                    entity_ecf::Value::Map(vec![
                        (text("name"), text("ok.txt")),
                        (text("entity_path"), text("d/ok.txt")),
                        (text("entry_type"), text("file")),
                    ]),
                ]),
            ),
        ]));
        let entity = entity_entity::Entity::new(TYPE_DIRECTORY, data).unwrap();
        let back = read_directory(&entity).expect("a listing with bad rows still reads");
        let names: Vec<&str> = back.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["ok.txt"], "a droppable row took the whole listing with it");
    }

    /// ✅ **`K-16`'s gate, retired by the re-export that replaced it** — and the
    /// value it pins is kept, because the value is what mattered.
    ///
    /// It used to compare our hand-carried [`HANDLER`] against
    /// `entity_local_files::HANDLER_PATTERN` on native (`AP79`'s shape: the
    /// assertion on the arm that can make it, about a value both arms use), so a
    /// drift failed here rather than a remote peer answering `unknown handler`
    /// to a browser nobody is watching. [`HANDLER`] **is** `HANDLER_PATTERN`
    /// now, so there is nothing left to diverge.
    ///
    /// ⚠ What is still worth asserting is the **string**, on both arms: the
    /// handler name is a wire fact two implementations meet on, and a re-export
    /// makes us agree with the crate without saying what either of us says.
    #[test]
    fn the_handler_name_is_the_wire_string_both_implementations_meet_on() {
        assert_eq!(HANDLER, "local/files");
    }

    /// The two formatters agree with the constants they are built from, and the
    /// share path is not rewritten on the way through.
    #[test]
    fn the_handler_uri_and_share_path_are_one_expression_each() {
        assert_eq!(handler_uri("2KPeerB"), "entity://2KPeerB/local/files");
        assert_eq!(share_path("welcome.txt"), "local/files/shared/welcome.txt");
        // A nested name passes through whole — the browse surface walks
        // subdirectories of the share and a formatter must not flatten them.
        assert_eq!(share_path("docs/a.txt"), "local/files/shared/docs/a.txt");
    }
}
