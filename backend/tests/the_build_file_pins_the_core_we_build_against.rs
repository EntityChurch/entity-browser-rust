//! ⭐ **Every repository input of `.entity/build.toml` is pinned, and `core`'s pin is the core this
//! checkout builds against** (BUILD-FILE §3; `B-480` step 7). Every `make` verb mounts entity-core-rust at
//! `tools/core-rust.pin` beside this checkout, so this reads exactly the core our own build compiles, the
//! way B versions it (`entity_browser_backend::builds::tree_of_dir`), and compares it with the file's
//! `tree`. An unpinned input fails, and so does a pin left behind by `make core-bump`, naming the value to
//! write.
//!
//! Falsify (measured RED): one step's core pin with its `tree` removed; a `tree` one digit off.

use std::path::Path;

use entity_sdk_workload::manifest::{build_file_from_toml, InputFrom, BUILD_FILE};

#[tokio::test(flavor = "multi_thread")]
async fn every_input_is_pinned_and_core_is_the_core_we_build_against() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let text = std::fs::read_to_string(root.join(BUILD_FILE)).expect("the build file");
    let file = build_file_from_toml(&text).expect("it reads");
    let mut pins = Vec::new();
    for (name, step) in &file.steps {
        for (mount, from) in &step.inputs {
            if let InputFrom::Repository { id, tree, paths, .. } = from {
                let tree = tree.unwrap_or_else(|| {
                    panic!("step `{name}`, input `{mount}`: {id} is not pinned; give it `tree` (BUILD-FILE §3)")
                });
                pins.push((name.clone(), id.clone(), tree, paths.clone()));
            }
        }
    }
    assert!(pins.iter().any(|(_, id, ..)| id == "entity-core-rust"), "no step reads core");
    let core: Vec<_> = pins.iter().filter(|(_, id, ..)| id == "entity-core-rust").collect();
    let (_, _, tree, paths) = core[0];
    for (step, _, t, p) in &core {
        assert_eq!((t, p), (tree, paths), "step `{step}` pins another core than `{}`", core[0].0);
    }

    let scratch = tempfile::tempdir().expect("scratch");
    let at = root.join("../entity-core-rust");
    let got = entity_browser_backend::builds::tree_of_dir(&at, paths.as_deref(), scratch.path())
        .await
        .expect("the core we build against reads");
    assert_eq!(
        got.to_hex(),
        tree.to_hex(),
        "the core this checkout builds against ({}, tools/core-rust.pin) hands the tree {} over {:?}; \
         the build file pins {}. After `make core-bump`, write every `core` input's\n    tree = \"{}\"",
        at.display(),
        got.to_hex(),
        paths,
        tree.to_hex(),
        got.to_hex()
    );
}
