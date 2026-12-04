//! **Folders** — the directory noun the person's files have never had
//! (`B-83`, `DESIGN-2026-11-05-c` §2).
//!
//! [`crate::file_kinds::list`] produces a **flat** `Vec<FileRow>` and
//! `dom::files` draws it as a flat row list under five `Place` chips. There is
//! no directory, no nesting and no path column anywhere — which is why
//! *"copy their source over into my files"* has nowhere to land (a source tree
//! is a directory on arrival) and why `x-fs` cannot be projected onto this
//! surface at all. This module is the missing noun.
//!
//! ## ⛔⛔ The place is a LENS, not a folder — and this is the whole design
//!
//! The obvious shape is a root with five folders in it (`my-files/`, `saves/`,
//! `workspace/`, …). **It is wrong, and it is wrong in the one way this area
//! has already been wrong once.**
//!
//! A [`Place`] is derived from a file's *type tag*
//! ([`crate::file_kinds::kind_for`]) and it carries the **private vs listed**
//! distinction — `Offered` is the listed one, the other four are private. That
//! is `AP57`: a second permission system, living in types and namespaces, and
//! `B-9` exists to unwind it onto grants. **If the place becomes a folder, the
//! folder is what decides who may read** — so a "convergence" that replaced
//! three types with one type and three folders would have changed **nothing**,
//! which is `B-83`'s own stated rule:
//!
//! > *privacy is not a type, a namespace or a prefix. The folder is a place;
//! > the grant is the authority.*
//!
//! ⇒ **Folders live INSIDE a place.** A place stays a filter over the same
//! files, a folder is a location within what that filter selected, and neither
//! one is an authority. The five places becoming *views over one tree* means
//! exactly this: one set of files, five lenses, and a directory structure that
//! is orthogonal to both.
//!
//! ## Where the paths come from: DERIVED, not stored
//!
//! ⚠ **No bytes move and nothing is re-keyed by this module.** It is pure: it
//! reads the rows [`crate::file_kinds::list`] already built and derives a
//! directory structure from the addresses those rows already have.
//!
//! ⛔⛔ **And they come from the FILE's own path, never from its address** —
//! [`path_of`] carries the full reasoning and the regression that earned it,
//! because the first version of this module got it the other way round.
//!
//! | place | path within it | comes from |
//! |---|---|---|
//! | `Workspace` | ⭐ `{path}` — **nested** | a real stored relative path: `workspace.rs` keys a file at `{prefix}{path}` and `path` contains `/`. The nesting has existed all along and the window has been flattening it into a name |
//! | `MyFiles` · `AppFiles` · `Saves` · `Offered` | flat — `{name}` | their names carry no separator. **Deliberately unchanged**: `{set}/{app}` is how this host *addresses* a file and is already shown in the row's `owner` column in a person's own words, so making it directory depth charges two clicks for information that was already there |
//!
//! ⛔⛔ **The gap this module makes visible rather than closes: `MyFiles` has no
//! path in STORAGE.** `user_files` keys a file at `files/{blob-hex}` with a flat
//! `name`, so there is genuinely nowhere to put `src/main.rs` — two files called
//! `main.rs` in different folders are one name and two hashes. Deriving a path
//! here cannot fix that; **only re-keying the stored entities can**, and that
//! moves a person's bytes (`R8`: *the publisher's bytes can be fetched again;
//! the person's cannot*), which is a re-key decision
//! ([`crate::apps::identity::rekey_decision`]) and not something to do inside a
//! display refactor. ⇒ **a separate increment, named here so it is not mistaken
//! for done.** Until it lands, *fork a release's source into my files* can
//! deliver a flat set of files with their paths in their names, which is worse
//! than a tree and better than nothing — and the window will say so.

use crate::file_kinds::{FileRef, FileRow, Place};

/// A directory in the person's files. `children` holds sub-folders then files,
/// each already sorted, so a render is a walk and never a sort.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Folder {
    /// This folder's own name — empty for the root of a place.
    pub name: String,
    /// `"/"`-joined path from the place root, no leading or trailing slash.
    /// Empty for the root.
    pub path: String,
    /// Sub-folders, sorted by name.
    pub folders: Vec<Folder>,
    /// Files directly in this folder, sorted by name.
    pub files: Vec<FileRow>,
}

impl Folder {
    /// Every file at or below this folder. The count a folder row shows, and
    /// the reason it is a method rather than a stored field: a stored count is
    /// a second source of truth for the same fact.
    pub fn file_count(&self) -> usize {
        self.files.len() + self.folders.iter().map(Folder::file_count).sum::<usize>()
    }

    /// Total bytes at or below this folder.
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum::<u64>()
            + self.folders.iter().map(Folder::total_size).sum::<u64>()
    }

    /// Walk to a sub-folder by its `"/"`-joined path, relative to this one.
    /// `None` when any segment is missing — a navigation that cannot resolve is
    /// a refusal, never silently the root (which would show a person the whole
    /// place and call it the folder they asked for).
    pub fn at(&self, path: &str) -> Option<&Folder> {
        let mut here = self;
        if path.is_empty() {
            return Some(here);
        }
        for segment in path.split('/') {
            if segment.is_empty() {
                continue;
            }
            here = here.folders.iter().find(|f| f.name == segment)?;
        }
        Some(here)
    }

    /// Is this folder, and everything under it, empty of files?
    pub fn is_empty(&self) -> bool {
        self.file_count() == 0
    }
}

/// The path a row occupies **within its place** — *the file's own path*, and
/// nothing else.
///
/// ⛔⛔ **This function derives folders from the PERSON's structure, never from
/// the system's addressing — and the first version of it did the opposite.**
///
/// That version built `{set}/{app}/{name}` for a kept file and
/// `{set}/{id}.json` for a save, on the reasoning that `B-83` asks for *"a
/// folder per app"*. The result was that **every flat place grew two levels of
/// folders a person has to click through to reach one file**: *App files*
/// opened on `📁 apps 1` instead of the file, and the `e2e_worker` phase that
/// looks for a kept file's row at the root of that place would have failed —
/// which is how it was caught, before it shipped.
///
/// ⇒ **`{set}/{app}` is an ADDRESS, not a folder.** It is how this host keys a
/// file's entity; it is already shown to a person in the row's `owner` column,
/// in their own words (*"File Probe"*, not `apps/file-probe`); and turning it
/// into directory depth charges two clicks for information that was already on
/// the row. `B-83`'s *"a folder per app"* is about the **converged storage** —
/// `kept_files` becoming real folders in My files — which moves a person's
/// bytes and is a different increment. A display derivation cannot and must not
/// stand in for it.
///
/// ⇒ the rule, in one sentence: **a folder exists when a file's own path says
/// so.** Which means:
///
/// | place | result | why |
/// |---|---|---|
/// | `Workspace` | ⭐ **nested** | `workspace.rs` stores a relative path and it genuinely contains `/` — real folders the window was flattening into a name |
/// | `MyFiles` · `AppFiles` · `Saves` · `Offered` | **flat, exactly as before** | their names carry no separator, so nothing nests and nothing moved |
///
/// Strictly additive: the one place with stored nesting gains folders, and every
/// place that was a flat list still is one.
///
/// ⚠ Returns the *full* path including the file's own name, `"/"`-separated.
pub fn path_of(row: &FileRow) -> String {
    match &row.file {
        // ⭐ The only stored nesting in the model: `path` is relative to the
        // app's workspace and may contain `/`. The app it belongs to stays in
        // `owner`, where it already was.
        FileRef::Work { path, .. } => path.clone(),
        // Everything else is its own name. A name that happens to contain `/`
        // nests — which is the flat-delivery interim the module doc describes
        // for a fork, and not a thing this function decides.
        _ => row.name.clone(),
    }
}

/// Build one place's folder tree from the flat rows.
///
/// Rows whose place is not `place` are ignored, so a caller may pass the whole
/// listing — which is what makes the places *views over one tree* rather than
/// five separate reads.
pub fn folder_of(rows: &[FileRow], place: Place) -> Folder {
    let mut root = Folder::default();
    for row in rows.iter().filter(|r| r.place() == place) {
        let full = path_of(row);
        let mut segments: Vec<&str> = full.split('/').filter(|s| !s.is_empty()).collect();
        // The last segment is the file itself; everything before it is folders.
        // ⚠ A path that is all separators would leave nothing — the row still
        // has to land somewhere, so it lands in the root under its own name
        // rather than being dropped. A file a person can see and act on beats a
        // file that silently is not there.
        let leaf = segments.pop().unwrap_or("");
        let mut here = &mut root;
        let mut walked = String::new();
        for segment in segments {
            if !walked.is_empty() {
                walked.push('/');
            }
            walked.push_str(segment);
            let idx = match here.folders.iter().position(|f| f.name == segment) {
                Some(i) => i,
                None => {
                    here.folders.push(Folder {
                        name: segment.to_string(),
                        path: walked.clone(),
                        ..Default::default()
                    });
                    here.folders.len() - 1
                }
            };
            here = &mut here.folders[idx];
        }
        let mut placed = row.clone();
        // ⭐ The row's `name` becomes its LEAF name, not its whole path. A
        // workspace file called `src/main.rs` is `main.rs` in a folder called
        // `src` — which is the entire point of this module, and the line that
        // changes what a person sees.
        if !leaf.is_empty() {
            placed.name = leaf.to_string();
        }
        here.files.push(placed);
    }
    sort_folder(&mut root);
    root
}

fn sort_folder(folder: &mut Folder) {
    folder.folders.sort_by(|a, b| a.name.cmp(&b.name));
    folder.files.sort_by(|a, b| a.name.cmp(&b.name).then(a.when_ms.cmp(&b.when_ms)));
    for sub in &mut folder.folders {
        sort_folder(sub);
    }
}

/// Emit a folder as a `local/files/directory` entity (§2.2) with a
/// `local/files/directory/entry` per child (§2.3) — **the spec's noun, spoken
/// by this host for the first time** (`B-75` increment 1 made it spellable;
/// this is the first thing that says it).
///
/// ⚠ **A projection, not a store.** Nothing persists this; it is the shape an
/// `x-fs` `list` reply is built from and the shape a cross-impl comparison can
/// be made against. The files themselves stay exactly where they are, in the
/// five models `B-83` converges — this is what makes the convergence
/// *expressible* before anything is migrated.
///
/// `entity_path` is the path within the place, which is what an app addressing
/// `{slot}:/{path}` means — deliberately **not** a `/{peer}/…` tree path: an
/// app learns nothing about where the folder actually is (`DESIGN-2026-11-05-c`
/// §3, sentence 3).
pub fn as_directory(folder: &Folder) -> crate::local_files::DirectoryData {
    use crate::local_files::DirectoryEntryData;

    let base = |name: &str| {
        if folder.path.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", folder.path, name)
        }
    };
    let mut children: Vec<DirectoryEntryData> = folder
        .folders
        .iter()
        .map(|f| DirectoryEntryData {
            name: f.name.clone(),
            entity_path: f.path.clone(),
            entry_type: ENTRY_DIRECTORY.to_string(),
            // ⚠ A directory reports no size. The spec's field is optional and a
            // folder's "size" is a derived total, not a property of the
            // directory record — `Folder::total_size` is where a surface that
            // wants it should ask.
            size: None,
            modified_at: None,
        })
        .collect();
    children.extend(folder.files.iter().map(|f| DirectoryEntryData {
        name: f.name.clone(),
        entity_path: base(&f.name),
        entry_type: ENTRY_FILE.to_string(),
        size: Some(f.size),
        // `when_ms` is milliseconds; §2's `modified_at` is SECONDS, the same
        // asymmetry `file_kinds::list` already documents in the other
        // direction. Converted here rather than carried wrong.
        modified_at: f.when_ms.map(|ms| ms / 1000),
    }));
    crate::local_files::DirectoryData {
        path: folder.path.clone(),
        children,
        modified_at: None,
    }
}

/// §2.3's `entry_type` for a directory — the spelling the `local/files` handler
/// writes and `views::file_transfer::model::decode_listing` already matches on.
pub const ENTRY_DIRECTORY: &str = "directory";
/// §2.3's `entry_type` for a file.
pub const ENTRY_FILE: &str = "file";

#[cfg(test)]
mod tests {
    use super::*;

    fn work(set: &str, app: &str, path: &str, size: u64) -> FileRow {
        FileRow {
            name: path.to_string(),
            size,
            owner: format!("{set}/{app}"),
            when_ms: None,
            file: FileRef::Work {
                set: set.to_string(),
                app: app.to_string(),
                path: path.to_string(),
            },
        }
    }

    fn mine(name: &str, size: u64) -> FileRow {
        FileRow {
            name: name.to_string(),
            size,
            owner: String::new(),
            when_ms: None,
            file: FileRef::Mine { blob_hex: format!("{name}-hash") },
        }
    }

    fn kept(set: &str, app: &str, name: &str) -> FileRow {
        FileRow {
            name: name.to_string(),
            size: 1,
            owner: app.to_string(),
            when_ms: None,
            file: FileRef::Kept {
                set: set.to_string(),
                app: app.to_string(),
                blob_hex: format!("{name}-hash"),
            },
        }
    }

    /// ⭐⭐ **The finding this module was written on.** A workspace file called
    /// `src/main.rs` has had a real nested path in storage all along, and the
    /// Files window has been drawing it as a flat row whose *name* contains
    /// slashes. Here it is a folder.
    #[test]
    fn stored_nesting_becomes_folders_and_the_name_becomes_the_leaf() {
        let rows = vec![
            work("apps", "iade", "src/main.rs", 10),
            work("apps", "iade", "src/lib/util.rs", 20),
            work("apps", "iade", "README.md", 5),
        ];
        let root = folder_of(&rows, Place::Workspace);

        // The root holds README.md and a `src/` folder — the app is NOT a
        // folder, it is the row's `owner` (see `path_of`).
        assert_eq!(root.files.len(), 1, "only README.md is loose at the root");
        assert_eq!(root.files[0].name, "README.md");
        assert_eq!(root.folders.len(), 1);
        assert_eq!(root.folders[0].name, "src");

        let src = root.at("src").expect("src/ exists");
        assert_eq!(src.files.len(), 1);
        assert_eq!(
            src.files[0].name, "main.rs",
            "the row's name is the LEAF, not the whole path — this is the line that \
             changes what a person sees"
        );
        assert_eq!(src.folders.len(), 1, "src/lib/ exists");
        let lib = root.at("src/lib").expect("nested two deep");
        assert_eq!(lib.files[0].name, "util.rs");

        // …and the totals roll up, which is what a folder row shows.
        assert_eq!(root.file_count(), 3);
        assert_eq!(root.total_size(), 35);
        assert_eq!(src.file_count(), 2, "src/ counts what is under lib/ too");
        assert_eq!(src.total_size(), 30);

        // The FileRef is untouched, so every action still addresses the real
        // stored file by its real path — a display tree must not change what a
        // press acts on.
        assert_eq!(
            src.files[0].file,
            FileRef::Work {
                set: "apps".into(),
                app: "iade".into(),
                path: "src/main.rs".into()
            }
        );
        // …and the app it belongs to is still on the row, which is what makes
        // dropping the `{set}/{app}` folders safe.
        assert_eq!(src.files[0].owner, "apps/iade");
    }

    /// ⛔⛔ **The regression this module shipped and then did not** — kept as a
    /// gate because it was caught by reading an e2e assertion, not by a test.
    ///
    /// The first `path_of` built `{set}/{app}/{name}` for a kept file, so *App
    /// files* opened on a folder row and the file a person came for was two
    /// clicks away. **A flat place must stay flat**: `{set}/{app}` is an
    /// address, it is already in the row's `owner`, and `e2e_worker` looks for
    /// `[data-field="files-row"][data-file-name="probe-out.txt"]` at the root of
    /// that place.
    #[test]
    fn a_place_whose_files_have_no_path_stays_exactly_as_flat_as_it_was() {
        let rows = vec![
            kept("apps", "file-probe", "probe-out.txt"),
            kept("apps", "iade", "note.txt"),
            kept("games", "chess", "board.png"),
            mine("photo.jpg", 2),
            FileRow {
                name: "chess.json".into(),
                size: 10,
                owner: "games/chess".into(),
                when_ms: None,
                file: FileRef::Save { set: "games".into(), id: "chess".into() },
            },
            FileRow {
                name: "shared.txt".into(),
                size: 1,
                owner: String::new(),
                when_ms: None,
                file: FileRef::Offer { blob_hex: "abc".into() },
            },
        ];
        for place in [Place::AppFiles, Place::MyFiles, Place::Saves, Place::Offered] {
            let root = folder_of(&rows, place);
            assert!(
                root.folders.is_empty(),
                "{} grew a folder — a person now clicks to reach a file that used to be \
                 in front of them: {:?}",
                place.key(),
                root.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
            );
            // Every file is directly in the root, under its own name.
            assert_eq!(root.files.len(), root.file_count());
        }
        // The one the e2e presses, by name, at the root.
        let app_files = folder_of(&rows, Place::AppFiles);
        assert!(
            app_files.files.iter().any(|f| f.name == "probe-out.txt"),
            "the kept file the e2e looks for is not at the root of App files"
        );
    }

    /// ⛔⛔ **The rule that must survive the refactor**, as a gate: the place
    /// does NOT appear in any path.
    ///
    /// A `Place` carries the private/listed distinction (`AP57`), so a place
    /// that became a folder would make the folder the authority — which is the
    /// mistake `B-9` exists to unwind and the one `B-83` explicitly forbids.
    /// Folders live inside a place; a place is a lens.
    #[test]
    fn a_place_is_never_a_path_segment() {
        let rows = vec![
            mine("photo.jpg", 1),
            work("apps", "iade", "src/main.rs", 1),
            kept("games", "chess", "board.png"),
        ];
        for place in Place::ALL {
            let root = folder_of(&rows, place);
            let mut stack = vec![&root];
            while let Some(f) = stack.pop() {
                for segment in f.path.split('/').filter(|s| !s.is_empty()) {
                    for p in Place::ALL {
                        assert_ne!(
                            segment,
                            p.key(),
                            "the place '{}' became a folder — privacy is back in a prefix",
                            p.key()
                        );
                    }
                }
                stack.extend(f.folders.iter());
            }
        }
    }

    /// Each place selects only its own rows, from one whole listing — which is
    /// what *"five views over one tree"* means operationally.
    #[test]
    fn a_place_is_a_filter_over_the_whole_listing() {
        let rows = vec![
            mine("photo.jpg", 3),
            work("apps", "iade", "a.rs", 1),
            kept("games", "chess", "board.png"),
        ];
        assert_eq!(folder_of(&rows, Place::MyFiles).file_count(), 1);
        assert_eq!(folder_of(&rows, Place::Workspace).file_count(), 1);
        assert_eq!(folder_of(&rows, Place::AppFiles).file_count(), 1);
        assert_eq!(folder_of(&rows, Place::Saves).file_count(), 0);
        assert!(folder_of(&rows, Place::Saves).is_empty());
    }

    /// ⚠ **Two apps' same-named working files share a folder, and that is
    /// accepted rather than fixed here.**
    ///
    /// Dropping the `{set}/{app}` prefix means app A's `src/main.rs` and app
    /// B's sit side by side in one `src/`. They stay **distinguishable** — the
    /// `owner` column is rendered on every row and says which app — and the
    /// flat list they replace mixed the two apps just as thoroughly. Grouping
    /// Workspace by app is a legitimate later question; inventing two levels of
    /// directory for every other place was not the way to answer it.
    #[test]
    fn two_apps_share_a_folder_and_stay_told_apart_by_their_owner() {
        let rows = vec![
            work("apps", "iade", "src/main.rs", 1),
            work("apps", "llm-chat", "src/main.rs", 2),
        ];
        let root = folder_of(&rows, Place::Workspace);
        assert_eq!(root.folders.len(), 1, "one src/, shared");
        let src = root.at("src").unwrap();
        assert_eq!(src.files.len(), 2);
        let owners: Vec<&str> = src.files.iter().map(|f| f.owner.as_str()).collect();
        assert!(owners.contains(&"apps/iade") && owners.contains(&"apps/llm-chat"), "{owners:?}");
        // …and each still addresses its own stored file.
        assert_ne!(src.files[0].file, src.files[1].file);
    }

    /// ⛔ **The named gap, as a gate so it is not mistaken for done.** `MyFiles`
    /// is flat because `user_files` stores no path — a fact about storage that
    /// no display derivation can fix. Closing it re-keys a person's bytes
    /// (`R8`), which is its own increment.
    #[test]
    fn my_files_is_flat_because_storage_has_no_path_for_it() {
        let rows = vec![mine("a.txt", 1), mine("b.txt", 2)];
        let root = folder_of(&rows, Place::MyFiles);
        assert!(
            root.folders.is_empty(),
            "My files grew a folder — if storage gained a path, update this gate and the \
             module doc's named gap together"
        );
        assert_eq!(root.file_count(), 2);

        // ⚠ And the consequence, stated: a name that LOOKS like a path is still
        // one flat name, because the name is all `user_files` has.
        let slashed = vec![mine("src/main.rs", 1)];
        let root = folder_of(&slashed, Place::MyFiles);
        assert_eq!(
            root.folders.len(),
            1,
            "a slash in a stored NAME does nest — which is the flat-delivery \
             interim the module doc describes, not real path storage"
        );
    }

    /// ⭐ The first thing in this tree to speak `local/files/directory`, and it
    /// round-trips through the vocabulary's own encoder.
    #[test]
    fn a_folder_projects_onto_the_spec_directory_noun() {
        let rows = vec![
            work("apps", "iade", "src/main.rs", 10),
            work("apps", "iade", "README.md", 5),
        ];
        let root = folder_of(&rows, Place::Workspace);

        let dir = as_directory(&root);
        assert_eq!(dir.path, "", "the place root");
        assert_eq!(dir.children.len(), 2, "one folder + one file");

        // Folders first, then files — a render is a walk, not a sort.
        assert_eq!(dir.children[0].entry_type, ENTRY_DIRECTORY);
        assert_eq!(dir.children[0].name, "src");
        assert_eq!(dir.children[0].entity_path, "src");
        assert_eq!(dir.children[0].size, None, "a directory reports no size");

        assert_eq!(dir.children[1].entry_type, ENTRY_FILE);
        assert_eq!(dir.children[1].name, "README.md");
        assert_eq!(dir.children[1].entity_path, "README.md");
        assert_eq!(dir.children[1].size, Some(5));

        // …and a nested folder's own projection roots at its own path.
        let src = as_directory(root.at("src").unwrap());
        assert_eq!(src.path, "src");
        assert_eq!(src.children[0].name, "main.rs");
        assert_eq!(src.children[0].entity_path, "src/main.rs");

        // ⭐ Through THEIR encoder and back through our reader — so this
        // projection is wire-shaped, not merely struct-shaped.
        let entity = dir.to_entity().expect("the spec's directory entity builds");
        assert_eq!(entity.entity_type, crate::local_files::TYPE_DIRECTORY);
        let back = crate::local_files::read_directory(&entity).expect("and reads back");
        assert_eq!(back.path, "");
        let names: Vec<&str> = back.children.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["src", "README.md"]);

        // ⚠ `entry_type` matches the spelling the existing browse decoder keys
        // on, so one surface's "directory" is the other's.
        assert_eq!(ENTRY_DIRECTORY, "directory");
    }

    /// Navigation refuses rather than silently answering with the root — which
    /// would show a person a whole place and call it the folder they asked for.
    #[test]
    fn walking_to_a_folder_that_is_not_there_refuses() {
        let rows = vec![work("apps", "iade", "src/lib/a.rs", 1)];
        let root = folder_of(&rows, Place::Workspace);
        assert!(root.at("src/lib").is_some());
        assert!(root.at("src/nope").is_none());
        assert!(root.at("nope").is_none());
        // The empty path is the folder itself, which is how a root renders.
        assert_eq!(root.at("").map(|f| f.path.as_str()), Some(""));
        // Leading/trailing separators are tolerated on the way in — a caller
        // building a breadcrumb should not have to normalize first.
        assert!(root.at("/src/lib/").is_some());
    }
}
