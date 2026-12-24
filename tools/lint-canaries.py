"""lint-canaries — every lint in `make lint` must still SEE: a committed canary it has to find (plan §3b Q3).

In P5–P6 at least six lints went blind on a *pure move* and stayed green: a glob of a moved
directory is empty, a helper-following scope stopped at a file that had become two, a census
window ran past its subject, a path spelled in pieces was not read (`REVIEW-2026-11-23-b` §4.2).
Each was caught by a session's diligence, by hand, once, and the falsification was reverted.
**A lint that finds nothing prints byte-identically to a lint that can no longer look.**

So each lint gets a standing falsification. For every command in the Makefile's `LINT_CHECKS`
(the population is DERIVED from the Makefile, never kept here, AP77) this:

1. copies the working tree (`git ls-files -co --exclude-standard`) into a scratch directory, with
   every sibling of this checkout symlinked beside it so `../entity-core-rust` still resolves;
2. runs the lint there unplanted, which must be GREEN (otherwise a red canary proves nothing);
3. plants each of its canaries, one at a time, and runs it again, which must be RED, and print the
   canary's needle when the row names one, so it is red for the canary's reason.

A canary is planted **where the lint is supposed to look and where a move would take it**: the
named file, the globbed directory, the unit a helper-follow spans. It is planted into a file or
directory that EXISTS: a canary whose home has moved is a red that names the lint to re-check, the
same red a moved scan target should have given. A lint with no row and no exemption is a red.

A plant never writes outside the copy: siblings are symlinks, and a path that resolves through one
is refused.

    python3 tools/lint-canaries.py              # every lint
    python3 tools/lint-canaries.py ui-lint      # the rows whose command contains this
    python3 tools/lint-canaries.py --keep       # leave the scratch trees, print where

What this cannot see: a lint blind to a spelling no canary spells. Every new blind spot found is a
new row here, in the same commit as the lint's fix.
"""
import concurrent.futures
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
SELF = "python3 tools/lint-canaries.py"
TIMEOUT = 600
# Under the ignored `target/`, not `/tmp`: eight 34 MB copies at once exhaust a per-user tmpfs quota.
SCRATCH = os.path.join(ROOT, "target", "lint-canaries")

# A plant is one of:
#   ("append",  path, text)           — the file must exist
#   ("new",     path, text)           — its directory must exist, the file must not
#   ("newdir",  path, text)           — its directory must NOT exist, the directory above it must: a file
#                                       in a subdirectory that is new, the shape a move into one makes
#   ("replace", path, old, new)       — `old` must occur in the file; the first occurrence is replaced
# A row is (label, [plants], needle-or-None). All of a row's plants go in together.
#
# The homes are the places a move takes: each part's directory, the directories P5/P6 made
# (`shell/app/`, `domain/content_site/`), the one file a lint is keyed to. A new-file canary is
# named `lint_canary.rs` so a kept copy is easy to read.
C = "lint_canary.rs"
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from members import owned, SDK_APP  # noqa: E402  (derived from Cargo.toml, AP77)
# Every directory of code we own: the members and the application SDK in core-rust (`B-345`).
MEMBERS = owned()
# Where the SDK's crates are planted into: a real copy inside the scratch tree (`make_copy`).
SDK = SDK_APP.replace(os.sep, "/") + "/"
ATOM = 'fn lint_canary(d: &web_sys::Document) { let _ = d.create_element("button"); }\n'
PROSE = 'fn lint_canary(e: &web_sys::Element) { e.set_text_content(Some("The canary sentence a person would read")); }\n'
WOR = ("fn lint_canary(peers: &Peers, p: &str) {\n"
       "    let v = peers.get_entity(p).unwrap_or_default();\n"
       "    peers.dispatch_write(p, v);\n}\n")
WOR_PORT = ("fn lint_canary(port: &dyn HostPeer, p: &str) {\n"
            "    let v = port.read(p).entity().unwrap_or_default();\n"
            "    port.seed_write(p, v);\n}\n")
SYNC_PORT = "fn lint_canary(port: &dyn HostPeer, p: &str) { if port.hash_at(p).is_none() { port.seed_write(p, 1); } }\n"
SYNC_HELPER = "pub(super) fn lint_canary_read(peers: &Peers, p: &str) -> bool { peers.has_entity(p) }\n"
SYNC_WRITER = ("fn lint_canary_write(peers: &Peers, p: &str) {\n"
               "    if !super::lint_canary_a::lint_canary_read(peers, p) { peers.dispatch_write(p, 1); }\n}\n")
FIDELITY = ("fn lint_canary(peers: &Peers, e: &Entity) {\n"
            "    let m = Manifest::from_entity(e).unwrap();\n"
            "    peers.seed_write(\"/p/x\", m.to_entity());\n}\n")
PHYS = 'const LINT_CANARY: &str = "margin-left: 4px";\n'
OPEN = "fn lint_canary() { let c = PeerConfig { debug_open_grants: true }; }\n"

CANARIES = {
    "./tools/ui-lint.sh": [
        ("raw atom in dom/", [("new", "src/shell/dom/" + C, ATOM)], C),
        ("raw atom in views/", [("new", "src/shell/views/" + C, ATOM)], C),
        ("inline style string in views/", [("new", "src/shell/views/" + C, 'fn lint_canary(e: &web_sys::Element) { let _ = e.set_attribute("style", "color: red"); }\n')], C),
        ("raw hex colour in dom/", [("new", "src/shell/dom/" + C, 'const LINT_CANARY: &str = "#ff00aa";\n')], C),
        ("a scrolling focus() in views/", [("new", "src/shell/views/" + C, 'fn lint_canary(e: &web_sys::HtmlElement) { let _ = e.focus(); }\n')], C),
        ("autofocus in dom/", [("new", "src/shell/dom/" + C, 'fn lint_canary(e: &web_sys::Element) { let _ = e.set_attribute("autofocus", ""); }\n')], C),
        ("a second file listing in dom/", [("new", "src/shell/dom/" + C, 'const LINT_CANARY: &str = "fm-list";\nfn lint_canary() { let _ = ("class", "fm-list"); }\n')], C),
    ],
    "./tools/net-lint.sh": [
        ("raw fetch in rust", [("new", "src/shell/app/" + C, "fn lint_canary(w: &web_sys::Window) { let _ = w.fetch_with_str(\"/x\"); }\n")], None),
        ("raw fetch in rust, in a package", [("new", SDK + "published/src/" + C, "fn lint_canary(w: &web_sys::Window) { let _ = w.fetch_with_str(\"/x\"); }\n")], None),
        ("bare fetch in sw.js", [("append", "assets/sw.js", "fetch('/lint-canary');\n")], None),
        ("bare fetch in index.html", [("append", "index.html", "<script>fetch('/lint-canary')</script>\n")], None),
    ],
    "./tools/foreign-cache-lint.sh": [
        ("direct foreign fetch", [("new", "src/domain/" + C, "fn lint_canary() { let _ = fetch_manifest(\"x\"); }\n")], C),
        ("direct foreign fetch, in a package", [("new", SDK + "feed/src/" + C, "fn lint_canary() { let _ = fetch_manifest(\"x\"); }\n")], C),
    ],
    "./tools/cache-policy-lint.sh": [
        ("a vector flipped", [("replace", "tools/cache-policy-vectors.txt", "\nimmutable ", "\nmutable ")], None),
    ],
    "python3 tools/publish-doc-check.py": [
        ("a file the doc does not count", [("new", "src/domain/content_site/" + C, "\n")], None),
        ("a flag the doc does not list", [("append", "src/domain/content_site/publish.rs", 'const LINT_CANARY: &str = "--lint-canary";\n')], "--lint-canary"),
    ],
    "python3 tools/share-prefix-check.py": [
        ("the browser's spelling drifts", [("replace", "src/domain/files/local_files.rs", 'pub const SHARE_PREFIX: &str = "host/filesystem/shared/"', 'pub const SHARE_PREFIX: &str = "host/filesystem/lint-canary/"')], None),
    ],
    "python3 tools/listing-arm-check.py": [
        ("an unlicensed raw scan", [("new", "src/shell/app/" + C, "fn lint_canary(p: &Peers) { let _ = p.tree_scan_async(\"x\"); }\n")], C),
    ],
    "python3 tools/open-grants-lint.py": [
        ("an open door in shell/app/", [("new", "src/shell/app/" + C, OPEN)], C),
        ("an open door in adapters/", [("new", "src/adapters/" + C, OPEN)], C),
    ],
    "python3 tools/write-over-read-lint.py": [
        ("a defaulted read that writes, in shell/app/", [("new", "src/shell/app/" + C, WOR)], None),
        ("a defaulted read that writes, in domain/", [("new", "src/domain/" + C, WOR)], None),
        ("a defaulted read that writes, in a package", [("new", SDK + "feed/src/" + C, WOR)], None),
        ("a defaulted PORT read that writes, in domain/", [("new", "src/domain/" + C, WOR_PORT)], None),
    ],
    "python3 tools/rewrite-ledger.py": [
        ("an unledgered read_for_write", [("new", "src/shell/views/" + C, "fn lint_canary(p: &Peers) { let _ = p.read_for_write(\"x\"); }\n")], "lint_canary"),
        ("an unledgered read_for_write, in a package", [("new", SDK + "feed/src/" + C, "fn lint_canary(p: &Peers) { let _ = p.read_for_write(\"x\"); }\n")], "lint_canary"),
        # The unit `rewrite-ledger` follows a helper across: `shell/app/` is one impl split in files.
        ("a sync read in one app/ file deciding a write in another", [
            ("new", "src/shell/app/lint_canary_a.rs", SYNC_HELPER),
            ("new", "src/shell/app/lint_canary_b.rs", SYNC_WRITER)], "lint_canary_write"),
        ("a sync PORT read deciding a write, in domain/", [("new", "src/domain/" + C, SYNC_PORT)], "lint_canary"),
    ],
    "./tools/ecf-lint.sh": [
        ("a non-canonical encoder", [("new", "src/adapters/" + C, "fn lint_canary() { let _ = ciborium::into_writer(&1, Vec::new()); }\n")], None),
        # In a package (12-08 (i)): the scan reads every member, and a move into one must not blind it.
        ("a non-canonical encoder, in a package", [("new", SDK + "feed/src/" + C, "fn lint_canary() { let _ = ciborium::into_writer(&1, Vec::new()); }\n")], None),
    ],
    "python3 tools/new-window.py --check": [
        ("an anchor the scaffold edits, moved", [("replace", "src/shell/views/mod.rs", "pub mod theme_editor;\n", "pub mod theme_editor; // moved\n")], "views_mod"),
    ],
    "python3 tools/fidelity-lint.py": [
        ("a decoded view written back", [("new", "src/domain/content_site/" + C, FIDELITY)], C),
        # One per package the scan reads (`SCANNED`): the folder loop moved into `files-host/` and a
        # scan of `src/` alone retired a row by losing sight of it (S4.1, `DESIGN-2026-11-27-j` §6.1).
        *[(f"a decoded view written back, in {d}/", [("new", f"{d}/src/" + C, FIDELITY)], C)
          for d in MEMBERS],
        # In a real file, after its early test-only items and before its test module: the region a cut
        # at the first `#[cfg(test)]` never read. A new file has no such region. (The feed's records moved
        # to `feed-host` on 12-08 (i), and the canary with them.)
        ("a decoded view written back, after an early test-only item", [
            ("replace", SDK + "feed/src/records.rs", "\n#[cfg(test)]\nmod tests {", "\n" + FIDELITY + "\n#[cfg(test)]\nmod tests {")],
         "feed/src/records.rs"),
    ],
    "./tools/vocab-lint.sh": [
        # A DECLARED family: an undeclared tag in a family nothing declares is "NOT MEASURED", by design.
        ("a tag no spec declares, in a declared family", [("new", "src/domain/" + C, 'pub const LINT_CANARY_TYPE: &str = "app/feed/lint-canary-undeclared";\n')], None),
    ],
    "./tools/webrtc-slot-check.sh": [
        ("slot 0 moved", [("replace", "tools/e2e/webrtc-rung1/rung1_repro.sh", "PORT_A=$(( 4446 + STRIDE ))", "PORT_A=$(( 4448 + STRIDE ))")], "port_a"),
    ],
    "./tools/i18n-lint.sh": [
        ("raw prose in dom/", [("new", "src/shell/dom/" + C, PROSE)], C),
        ("raw prose in views/", [("new", "src/shell/views/" + C, PROSE)], C),
        ("raw prose in app/", [("new", "src/shell/app/" + C, PROSE)], C),
        ("raw prose in app_host/", [("new", "src/shell/app_host/" + C, PROSE)], C),
        # One per metric per directory the metric reads: the `find` behind `phys` and the prose
        # scan behind `raw` are two lists, and a raw canary cannot see a dropped `phys` directory.
        ("physical CSS in dom/", [("new", "src/shell/dom/" + C, PHYS)], C),
        ("physical CSS in views/", [("new", "src/shell/views/" + C, PHYS)], C),
        ("physical CSS in app_host/", [("new", "src/shell/app_host/" + C, PHYS)], C),
    ],
    "python3 tools/i18n_locale_check.py": [
        ("an overlay missing a key", [("replace", "locales/de.json", '"accesslog.actor_system_backend"', '"accesslog.lint_canary"')], None),
    ],
    "python3 tools/i18n_callsite_check.py": [
        ("a key EN does not have", [("new", "src/shell/app/" + C, 'fn lint_canary() -> String { crate::i18n::t("lint.canary_no_such_key", &[]) }\n')], "lint.canary_no_such_key"),
    ],
    "python3 tools/i18n_untranslated_check.py": [
        ("a non-Latin locale left in English", [("replace", "locales/ja.json", '"システムバックエンド"', '"System backend"')], None),
    ],
    "python3 tools/i18n_drift_check.py": [
        ("EN reworded, locales not", [("replace", "src/base/i18n.rs", '("btn.cancel", Message::Simple("Cancel"))', '("btn.cancel", Message::Simple("Cancel it"))')], "btn.cancel"),
    ],
    "python3 tools/memory-index-check.py": [
        ("an entry its row does not count", [("append", "docs/agents/memory/testing-and-the-gates.md", "- **a canary entry.**\n")], "testing-and-the-gates.md"),
        ("an area file with no row", [("new", "docs/agents/memory/lint-canary.md", "- **a canary entry.**\n")], "lint-canary.md"),
        ("a file in a subdirectory with no row", [("newdir", "docs/agents/memory/lint-canary/x.md", "- **a canary entry.**\n")], "lint-canary/x.md"),
        ("a total off its column", [("replace", "docs/agents/memory/INDEX.md", " entries**, the sum of the column", "0 entries**, the sum of the column")], "the total says"),
    ],
    "python3 tools/build-knob-lint.py --check": [
        # A new knob declared in build.rs and named in no guide — the shape all eight
        # undocumented ones had. Planted at the end of build.rs: the lint reads it textually.
        ("a build knob nobody documented",
         [("append", "build.rs",
           '\n// println!("cargo:rerun-if-env-changed=ENTITY_LINT_CANARY");\n')],
         "ENTITY_LINT_CANARY"),
    ],
    # ⭐ D29's gate. Three ways a decision about state can go unmade: a new field on the shell, a
    # field on a NEW window (the walk is derived from `views/`, so this is the move-blindness row),
    # and a `gap` that names no row to schedule it.
    "python3 tools/state-ledger-lint.py": [
        ("a renderer field nobody classified",
         [("replace", "src/shell/dom/mod.rs", "    desks: Rc<RefCell<", "    lint_canary_field: u8,\n    desks: Rc<RefCell<")],
         "lint_canary_field"),
        ("a field on a window nobody classified",
         [("new", "src/shell/views/settings/" + C,
           "pub struct LintCanaryWindow {\n    window_id: u64,\n    canary_choice: u8,\n}\n")],
         "LintCanaryWindow.canary_choice"),
        ("a gap with no backlog row",
         [("replace", "docs/architecture/specs/REFERENCE-WHERE-STATE-LIVES.md",
           "the show-debug-apps checkbox — session-only for `search`'s reason, deferred by the operator 12-03 (e), B-266",
           "the show-debug-apps checkbox — session-only for `search`'s reason, deferred by the operator 12-03 (e)")],
         "show_debug"),
    ],
    # A window does not do a verb's work: a new call in a window that has none (Settings), and one in a
    # file the baseline has never seen (the move-blindness row).
    "python3 tools/window-logic-lint.py": [
        ("a dispatch taken in a window",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(peers: &Peers) { let _ = peers.dispatch_handle(\"x\"); }\n")],
         "src/shell/views/settings/mod.rs"),
        ("a spawn in a new renderer file",
         [("new", "src/shell/dom/" + C, "fn lint_canary() { wasm_bindgen_futures::spawn_local(async {}); }\n")],
         C),
        # B-341 1d: the spellings the first version did not see. Each is one kind's only witness.
        ("a spawn through a wrapper",
         [("append", "src/shell/views/settings/mod.rs", "\nfn lint_canary() { spawn_task(async {}); }\n")],
         "spawn-via"),
        ("a window defining its own spawner",
         [("append", "src/shell/views/settings/mod.rs", "\nfn spawn_lint_canary() {}\n")],
         "spawner-def"),
        ("a write that skips dispatch",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(peers: &Peers, e: Entity) { peers.seed_write(\"p\", \"x\", e); }\n")],
         ": seed"),
        ("a remove on a writer",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(writer: DispatchHandle) { writer.remove(\"x\".into()); }\n")],
         ": remove"),
        ("a rewrite of data, not view state",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(peers: &Peers) { peers.rewrite(\"p\", data_path(), |_| None); }\n")],
         ": rewrite"),
        ("act around an inline block",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(d: DispatchHandle) { act(async move { d.put(e).await }, |_| {}); }\n")],
         "act-local"),
        ("act around a window's own function",
         [("append", "src/shell/views/settings/mod.rs",
           "\nfn lint_canary(d: DispatchHandle) { act(async move { super::local_verb(&d).await }, |_| {}); }\n")],
         "act-local"),
        # 12-16 (b): `use a::b::{self}` now binds `b`, so an SDK op imported that way passes. A window's
        # own module imported the same way must still read as local.
        ("act around a window module imported by `{self}`",
         [("append", "src/shell/views/settings/mod.rs",
           "\nuse crate::shell::views::{self as lint_views};\n"
           "fn lint_canary(d: DispatchHandle) { act(async move { lint_views::local_verb(&d).await }, |_| {}); }\n")],
         "act-local"),
        ("a handle taken in the composition root",
         [("new", "src/shell/app/" + C, "fn lint_canary(peers: &Peers) { let _ = peers.primary_dispatch_handle(); }\n")],
         C),
        ("a domain verb over &Peers that writes",
         [("new", "src/domain/feed/" + C,
           "pub fn lint_canary(peers: &Peers, e: Entity) { peers.put_and_wait(\"p\", \"x\", e); }\n")],
         "peers-verb"),
    ],
    # The shadow-root focus trap, shipped three times. A document read in a dom module, and one
    # in a file the lint has never seen (the move-blindness row).
    "python3 tools/theme-token-lint.py": [
        ("an undefined colour token in the page's stylesheet",
         [("replace", "index.html", "var(--status-warn, #d8b24a)", "var(--warn, #d8b24a)")],
         "--warn is defined by no theme"),
        ("an undefined colour token in a new module",
         [("new", "src/adapters/browser/" + C,
           "const S: &str = \"background:var(--surface-lint-canary, #000)\";\n")],
         "--surface-lint-canary"),
    ],
    "python3 tools/focus-read-lint.py": [
        ("a document focus read in a window module",
         [("append", "src/shell/dom/settings.rs",
           "\nfn lint_canary(d: &web_sys::Document) -> bool { d.active_element().is_some() }\n")],
         "src/shell/dom/settings.rs"),
        ("a focus read in a new file",
         [("new", "src/adapters/browser/" + C,
           "fn lint_canary(d: &web_sys::Document) -> bool { d.active_element().is_some() }\n")],
         C),
    ],
    "python3 tools/backlog-status.py --check": [
        # Planted at the END of the backlog, which is where a new row goes: a heading with no
        # closure token whose last subsection reads closed — the shape that made 88 look like 73.
        ("a row open in its heading and closed in its body",
         [("append", "docs/plans/BACKLOG.md",
           "\n## B-901 · a lint canary row, which reads open in its heading\n\n"
           "### ✅ BUILT — and the canary is that this subsection reads closed\n")], "B-901"),
    ],
    "./tools/agents-size-lint.sh": [
        # Sized past the cap from ANY size under it: a fixed 2 KiB went blind on 2026-11-25, when S4 took AGENTS.md
        # from 29,922 to 28,154 bytes and the planted file stayed under 30,720.
        ("AGENTS.md over its cap", [("append", "AGENTS.md", "x" * 32768 + "\n")], "AGENTS.md"),
    ],
    "./tools/structure-lint.sh": [
        ("a flat module at the root", [("new", "src/" + C, "\n")], None),
        ("a dead_code blindfold in app/", [("new", "src/shell/app/" + C, "#[allow(dead_code)]\nfn lint_canary() {}\n")], C),
    ],
    "python3 tools/part-map.py --check": [
        ("base reaching up into shell", [("new", "src/base/" + C, "use crate::shell::app::EntityApp;\n")], None),
        ("adapters reaching up into shell", [("new", "src/adapters/" + C, "use crate::shell::app::EntityApp;\n")], None),
    ],
    "python3 tools/enforcement-lint.py": [
        ("a clause naming a tool that is gone", [("append", "docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md",
                                                 "\n*Enforcement:* `tools/lint-canary-no-such-tool.py`.\n")], "lint-canary-no-such-tool"),
        # Memory is a source (S0 of the docs restructure): the AP catalog and GOTCHAS move there.
        ("a memory clause naming a tool that is gone", [("append", "docs/agents/memory/testing-and-the-gates.md",
                                                        "\n- *Enforcement:* `tools/lint-canary-no-such-tool.py`.\n")], "lint-canary-no-such-tool"),
        # A clause that leaves every source (a move out of view) must trip the floor, not print OK.
        ("a clause moved out of view", [("replace", "docs/architecture/specs/DISCIPLINE-REFRAME-BROWSER-SUBSTRATE.md",
                                          "306.6 MiB as one after keeping it, and a 40-file upload stopped at the 512 MiB ceiling. **Enforcement:**",
                                          "306.6 MiB as one after keeping it, and a 40-file upload stopped at the 512 MiB ceiling. **Enforced by:**")], "floor"),
    ],
    "python3 tools/src-path-lint.py": [
        ("a tool citing a path that is gone", [("append", "tools/part-map.py", "# src/shell/lint_canary_gone.rs\n")], "lint_canary_gone"),
        ("a canonical doc citing a path that is gone", [("append", "docs/architecture/guides/DEVELOPER-GUIDE.md", "\nSee `src/shell/lint_canary_gone.rs`.\n")], "lint_canary_gone"),
        ("a test citing a path that is gone", [("append", "tests/e2e_worker.rs", "// src/domain/lint_canary_gone.rs\n")], "lint_canary_gone"),
        # The two spellings `948c9a90` fixed, put back: a test path from the module's pre-P5 home.
        ("an --exact test path the move renamed", [("replace", "tests/e2e_worker.rs",
            '"domain::content_site::publish::tests::emit_gathered_feed_fixture"',
            '"content_site::publish::tests::emit_gathered_feed_fixture"')], "content_site::publish::tests"),
        ("a format! test path whose module moved", [("replace", "tests/e2e_worker.rs",
            'format!("domain::content_site::publish::tests::{name}")',
            'format!("content_site::publish::tests::{name}")')], "content_site::publish::tests"),
        # A census key in a string literal under src/ (file_kinds' blob-pointer census), put back
        # at its pre-move spelling.
        ("a src/ census naming a file by its old path", [("replace", "src/domain/files/file_kinds.rs",
            '("src/domain/files/file_offer.rs",', '("src/domain/file_offer.rs",')], "src/domain/file_offer.rs"),
        # The docs restructure's homes (S0): memory, a `[[living]]` glob, and a workspace member's code.
        ("a memory entry citing a path that is gone", [("append", "docs/agents/memory/testing-and-the-gates.md",
            "\n- See `src/shell/lint_canary_gone.rs`.\n")], "lint_canary_gone"),
        ("a [[living]] glob doc citing a path that is gone", [("append", "docs/architecture/guides/WORKFLOW-SUBSTRATE-INVENTORY.md",
            "\nSee `src/shell/lint_canary_gone.rs`.\n")], "lint_canary_gone"),
        ("a workspace member's census key naming a path that is gone", [("append", "backend/src/access_log.rs",
            '\nconst _LINT_CANARY: &str = "src/domain/lint_canary_gone.rs";\n')], "lint_canary_gone"),
        ("a test path to an item that is gone", [("replace", "tests/e2e_worker.rs",
            '"domain::content_site::registry_publish::tests::emit_registry_walk_fixture"',
            '"domain::content_site::registry_publish::tests::emit_registry_walk_gone"')], "emit_registry_walk_gone"),
    ],
    "python3 tools/ref-lint.py": [
        # The docs restructure moves each of these definitions (S2–S4); a move out of view must be a red.
        ("an open BACKLOG row moved out of view", [("replace", "docs/plans/BACKLOG.md",
            "## B-2 · Paged / prefix-scoped registry navigation", "## Bx-2 · Paged / prefix-scoped registry navigation")], "`B-2`"),
        # An archived row is defined twice (its pointer heading and the archive's copy): out of view only if both go.
        ("an archived row moved out of view", [("replace", "docs/plans/BACKLOG.md",
            "## B-1 · i18n audit and catch-up pass", "## Bx-1 · i18n audit and catch-up pass"),
            ("replace", "docs/archive/BACKLOG-CLOSED.md",
            "## B-1 · i18n audit and catch-up pass", "## Bx-1 · i18n audit and catch-up pass")], "`B-1`"),
        # The heading moved to memory in S4 (2026-11-25), and GOTCHAS's stub is what cites it now.
        ("a heading renamed under its anchor", [("replace", "docs/agents/memory/windows-state-and-hydration.md",
            "## Windows, DOM & rendering", "## Windows and rendering")], "windows-dom--rendering"),
        ("an AP defined nowhere", [("append", "docs/agents/memory/testing-and-the-gates.md", "\n- see AP999.\n")], "AP999"),
        ("a memory area that does not exist", [("append", "docs/agents/memory/testing-and-the-gates.md",
            "\n- see `memory/lint-canary-gone`.\n")], "lint-canary-gone"),
    ],
    # Both rules, planted in a package that moves, outside its test module.
    "python3 tools/convention-ns-lint.py": [
        ("APP_ID in the SDK", [("append", SDK + "feed/src/kept.rs",
            "\nconst LINT_CANARY_NS: &str = APP_ID;\n")], "names APP_ID"),
        # Above the file's test module: the lint stops at `mod tests` on purpose (a test pins an address).
        ("the app's name spelled in the SDK", [("replace", SDK + "files/src/members.rs",
            "pub(crate) const MEMBER_TYPE",
            "const LINT_CANARY_PATH: &str = \"/p/app/entity-browser/lint-canary/\";\npub(crate) const MEMBER_TYPE")],
            "spells `entity-browser`"),
    ],
    # One per rule, each where a copy would come back: B's persistence (a member), the page's native arm
    # (this repo's `src/`), the Godot binding (ours, in core-rust's tree) and a package that moved.
    "python3 tools/peer-folders-lint.py": [
        ("a name rule in B", [("append", "backend/src/folder_loop.rs",
            "\nfn sanitize_name(raw: &str) -> String { raw.into() }\n")], "defines `sanitize_name`"),
        ("a collision rule in the page", [("replace", "src/adapters/storage/persistence.rs",
            "mod identity_keep;", "mod identity_keep;\nfn synthesize_name() {}")], "defines `synthesize_name`"),
        ("the ownership key in Godot", [("replace", "../entity-core-rust/bindings/godot/src/persistence.rs",
            "use entity_crypto::Keypair;", "use entity_crypto::Keypair;\nconst LINT_CANARY: &str = \"managed_by\";")],
            '`"managed_by"`'),
        ("the layout in a package", [("append", SDK + "duties/src/native.rs",
            "\nfn lint_canary(r: &std::path::Path) -> std::path::PathBuf { r.join(\"peers\") }\n")], 'joins `"peers"`'),
    ],
    # A domain file that takes the page's façade where the port would do. Above the test module: below it,
    # clippy's `items_after_test_module` already refuses production code.
    "python3 tools/peers-port-ratchet.py": [
        ("a new `Peers` use in src/domain", [("replace", "src/domain/open_target.rs", "#[cfg(test)]\nmod tests",
            "fn lint_canary(_p: &crate::adapters::entity::peers::Peers) {}\n\n#[cfg(test)]\nmod tests")],
            "src/domain/open_target.rs: 0 → 1"),
    ],
    # `src/domain` only shrinks (`B-345`, operator 12-14): a new file there, and a file that grew.
    "python3 tools/domain-shrink-ratchet.py": [
        ("a new file in src/domain", [("new", "src/domain/content_site/" + C, "// new logic belongs in an entity-sdk-* crate\n")],
            "NEW  src/domain/content_site/lint_canary.rs"),
        ("a domain file that grew", [("append", "src/domain/open_target.rs", "\n// grown\n")],
            "UP   src/domain/open_target.rs"),
    ],
    # AP101: the NEWEST handoff opens with the ruled order, every row with a state. A later handoff
    # becomes the newest, which is where the lint must look.
    "python3 tools/handoff-ruled-order-lint.py": [
        ("a newer handoff without the block", [("new", "docs/status/HANDOFF-2099-12-31-z-LINT-CANARY.md",
            "# canary\n\n## §0 Read first\n\nnext: whatever is ready\n")], "LINT-CANARY"),
        ("a ruled-order row with no state", [("new", "docs/status/HANDOFF-2099-12-31-z-LINT-CANARY.md",
            "# canary\n\n## The ruled order\n\n| # | item | state |\n|---|---|---|\n| 1 | the release | soon |\n")],
            "carries no state"),
    ],
    # One row per PACKAGE the lint scans — its population is `PACKAGES` there, and a package added
    # without a row here is a package the gate never proves it can see (AP77).
    "python3 tools/package-export-lint.py": [
        ("an unnamed export in backend/", [("append", "backend/src/access_log.rs",
            "\npub fn lint_canary_unnamed_export() -> u8 { 7 }\n")], "lint_canary_unnamed_export"),
        # ⭐ The module-visibility half, planted as the red it really is: re-widen a wire codec's
        # module and its whole interior becomes export nothing names. This guards two things at
        # once — that the lint still TRACKS module visibility (a lint that ignored it would be red
        # here anyway, but one that treated every `pub(crate) mod` as closed would go green), and
        # that 11-27's `pub mod natpmp`/`pcp` → `pub(crate)` narrowing cannot be reverted in silence.
        ("a private module widened back to pub", [("replace", "backend/src/port_mapping.rs",
            "pub(crate) mod pcp {", "pub mod pcp {")], "result_meaning"),
        # The ledger's other direction: a baseline entry whose cause is gone must be a red, because
        # a stale entry is how a ledger starts lying.
        ("a stale baseline entry", [("append", "tools/package-export-baseline.txt",
            "backend/src/access_log.rs:fn lint_canary_no_longer_there\n")], "lint_canary_no_longer_there"),
    ],
    # ⭐ D28's gate. The canary that MATTERS is the discriminating one: the same claim, cited, must
    # stay green — so the gate is about the evidence and not about the word "no". The harness only
    # expresses red-when-planted, so that half is falsified by hand in `AUDIT-2026-11-27-b` A6 and
    # the rows below cover the two reds.
    "python3 tools/substrate-claim-lint.py": [
        ("an uncited substrate absence claim in a DESIGN", [("append",
            "docs/plans/DESIGN-2026-11-26-g-THE-NATIVE-PEER-KEEPS-THE-FOLDER-AND-THE-WINDOW-CONFIGURES-IT.md",
            "\nNo lint-canary operation exists in the kernel.\n")], "lint-canary operation"),
        ("an uncited substrate absence claim in a packet another seat reads", [("append",
            "docs/outbox/ROUTING-2026-11-25-a-entity-system-architecture-A-25E-2-KEEPING-A-FOLDER-CURRENT-BELONGS-IN-CORE-RUST-AND-OUR-HOST-KEEPS-ONLY-THE-DECISIONS-AND-THE-SURFACE.md",
            "\nThere is no lint-canary handler in the SDK.\n")], "lint-canary handler"),
        ("a stale baseline entry", [("append", "tools/substrate-claim-baseline.txt",
            "docs/plans/lint-canary.md:there is no kernel operation for the canary\n")], "lint-canary.md"),
    ],
    "python3 tools/doc-attr-lint.py": [
        ("a doc under an attribute in app/", [("new", "src/shell/app/" + C, "#[inline]\n/// lint canary\nfn lint_canary() {}\n")], C),
    ],
    # The census is DERIVED from core-rust's source, so the thing that can go wrong is the committed
    # copy drifting from the kernel — which is what happened for 17 days after `AUDIT-2026-11-10-f`
    # measured it correctly and nobody re-ran it. Planting a line in the committed census is exactly
    # that drift, from the other direction.
    "python3 tools/derive-substrate-ops.py --check": [
        ("a committed census that disagrees with the kernel", [("append",
            "docs/architecture/specs/attachments/substrate-census.md",
            "\n| `lint-canary` | 1 | lint-canary-op |\n")], "substrate-census.md"),
    ],
}

# Lints a canary cannot falsify, each with the reason. A reason is owed, not assumed.
EXEMPT = {
    SELF: "this harness; it fails on a lint with no row, which is its own falsification",
    "python3 tools/rustlex.py": "the shared lexer's own vectors; it reads no tree, so no move can narrow it — "
                                "every lint that imports it is canaried here",
    "python3 tools/auto-reclaim.py --self-test": "its own vectors: a fake tree with each rule's keep and remove case, "
                                                 "and it reads no tree of ours, so no move can narrow it",
    "./tools/tree-hygiene.sh": "asks git's index whether .gitignore covers a tracked path; it names no path and "
                               "globs no directory, so a move cannot take its input from it",
}


def lint_checks():
    """The `LINT_CHECKS :=` list, parsed the way `sh` would read the Makefile's quoting."""
    text = open(os.path.join(ROOT, "Makefile"), encoding="utf-8").read()
    m = re.search(r"^LINT_CHECKS\s*:=((?:.*\\\n)*.*)$", text, re.M)
    if not m:
        sys.exit("lint-canaries: no `LINT_CHECKS :=` in the Makefile — could not look is not clean")
    return shlex.split(m.group(1).replace("\\\n", " "))


def tree_files():
    """The tracked files, and an untracked one (a new file in the diff) only under a top-level
    directory the tracked tree has: a stray build directory at the root is not the tree."""
    def ls(*flags):
        out = subprocess.run(["git", "ls-files", *flags, "-z"], cwd=ROOT, capture_output=True,
                             check=True).stdout.decode()
        return [p for p in out.split("\0") if p and os.path.lexists(os.path.join(ROOT, p))]
    tracked = ls("-c")
    tops = {p.split("/", 1)[0] for p in tracked if "/" in p}
    return tracked + [p for p in ls("-o", "--exclude-standard") if p.split("/", 1)[0] in tops]


def make_copy(files):
    """`<tmp>/<parent>/<repo>` holds the copy; every sibling of the real checkout is a symlink, but for
    the application SDK, which is ours and copied (`B-345`)."""
    os.makedirs(SCRATCH, exist_ok=True)
    base = tempfile.mkdtemp(prefix="copy-", dir=SCRATCH)
    parent = os.path.join(base, os.path.basename(os.path.dirname(ROOT)))
    copy = os.path.join(parent, os.path.basename(ROOT))
    os.makedirs(copy)
    real_parent = os.path.dirname(ROOT)
    core = os.path.normpath(SDK_APP).split(os.sep)[1]  # `entity-core-rust`
    for name in os.listdir(real_parent):
        if name == os.path.basename(ROOT):
            continue
        if name != core:
            os.symlink(os.path.join(real_parent, name), os.path.join(parent, name))
            continue
        # ⭐ The application SDK is OURS in a sibling's tree (`B-345`): a canary must be plantable in
        # it, and a plant never writes to the sibling. So `bindings/` is a real copy (4 MB without
        # build output) and the rest of the sibling is symlinks, entry by entry. All of `bindings/`,
        # not `bindings/sdk-conventions/` alone: `os.walk` does not descend a symlinked subdirectory, and
        # enforcement-lint walks `bindings/` for the names memory cites (12-09 (f), its first run).
        real_core = os.path.join(real_parent, name)
        os.makedirs(os.path.join(parent, name))
        for entry in os.listdir(real_core):
            src_e, dst_e = os.path.join(real_core, entry), os.path.join(parent, name, entry)
            if entry == "bindings":
                shutil.copytree(src_e, dst_e, ignore=shutil.ignore_patterns("target", "target-*"), symlinks=True)
            else:
                os.symlink(src_e, dst_e)
    for rel in files:
        src, dst = os.path.join(ROOT, rel), os.path.join(copy, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        if os.path.islink(src):
            os.symlink(os.readlink(src), dst)
        else:
            shutil.copy2(src, dst)
    # The index, for the lints that ask git. Read through the real one; `GIT_OPTIONAL_LOCKS=0` (in
    # `run`) keeps a `git status` from refreshing it with the copy's stat data.
    os.symlink(os.path.join(ROOT, ".git"), os.path.join(copy, ".git"))
    return base, copy


def inside(copy, rel):
    path = os.path.realpath(os.path.join(copy, rel))
    # All of the sibling's `bindings/` is a real copy (`make_copy`), so all of it is plantable: the
    # Godot binding is ours as the SDK is (`peer-folders-lint`).
    homes = [os.path.realpath(copy), os.path.realpath(os.path.join(copy, os.path.dirname(SDK_APP)))]
    if not any(os.path.commonpath([path, h]) == h for h in homes):
        raise PlantError(f"`{rel}` resolves outside the copy ({path}) — a plant never writes there")
    return path


class PlantError(Exception):
    pass


def plant(copy, p):
    """Apply one plant; return how to undo it."""
    op, rel = p[0], p[1]
    path = inside(copy, rel)
    if op == "newdir":
        d = os.path.dirname(path)
        if not os.path.isdir(os.path.dirname(d)):
            raise PlantError(f"`{os.path.dirname(os.path.dirname(rel))}/` does not exist — the canary's home moved")
        if os.path.exists(d):
            raise PlantError(f"`{os.path.dirname(rel)}/` already exists — a new-directory canary must be new")
        os.mkdir(d)
        with open(path, "w", encoding="utf-8") as f:
            f.write(p[2])
        return lambda: shutil.rmtree(d)
    if op == "new":
        if not os.path.isdir(os.path.dirname(path)):
            raise PlantError(f"`{os.path.dirname(rel)}/` does not exist — the canary's home moved")
        if os.path.exists(path):
            raise PlantError(f"`{rel}` already exists — a new-file canary must be new")
        with open(path, "w", encoding="utf-8") as f:
            f.write(p[2])
        return lambda: os.unlink(path)
    if not os.path.isfile(path):
        raise PlantError(f"`{rel}` does not exist — the canary's home moved")
    before = open(path, encoding="utf-8").read()
    if op == "append":
        after = before + ("" if before.endswith("\n") else "\n") + p[2]
    elif op == "replace":
        if p[2] not in before:
            raise PlantError(f"`{rel}` no longer contains {p[2]!r} — the canary's anchor moved")
        after = before.replace(p[2], p[3], 1)
    else:
        raise PlantError(f"unknown plant op {op!r}")

    def undo():
        with open(path, "w", encoding="utf-8") as f:
            f.write(before)

    with open(path, "w", encoding="utf-8") as f:
        f.write(after)
    return undo


def run(cmd, copy):
    try:
        r = subprocess.run(["sh", "-c", cmd], cwd=copy, capture_output=True, timeout=TIMEOUT,
                           env=dict(os.environ, LC_ALL="C.UTF-8", GIT_OPTIONAL_LOCKS="0", TMPDIR=SCRATCH))
    except subprocess.TimeoutExpired:
        return 124, f"(timed out after {TIMEOUT} s)"
    return r.returncode, (r.stdout + r.stderr).decode(errors="replace")


def check(cmd, files, keep):
    """Every finding for one lint, as lines; empty is a pass."""
    rows = CANARIES[cmd]
    base, copy = make_copy(files)
    out = []
    try:
        rc, text = run(cmd, copy)
        if rc != 0:
            tail = "\n".join(text.strip().splitlines()[-6:])
            return [f"unplanted, it is already red in the copy (exit {rc}), so no canary can be read:\n{tail}"]
        for label, plants, needle in rows:
            undos = []
            try:
                for p in plants:
                    undos.append(plant(copy, p))
            except PlantError as e:
                for undo in reversed(undos):
                    undo()
                out.append(f"[{label}] {e}")
                continue
            rc, text = run(cmd, copy)
            for undo in reversed(undos):
                undo()
            if rc == 0:
                out.append(f"[{label}] planted and still GREEN — the lint no longer sees "
                           f"{', '.join(p[1] for p in plants)}")
            elif needle and needle not in text:
                tail = "\n".join(text.strip().splitlines()[-4:])
                out.append(f"[{label}] red (exit {rc}) but not for the canary: `{needle}` is not in its "
                           f"output:\n{tail}")
    finally:
        if keep:
            print(f"   kept {copy}")
        else:
            shutil.rmtree(base, ignore_errors=True)
    return out


def main(argv):
    keep = "--keep" in argv
    only = [a for a in argv if not a.startswith("--")]
    print(">> lint-canaries: every lint in LINT_CHECKS finds the canary planted where it must look")
    checks = lint_checks()
    fail = []
    for cmd in checks:
        if cmd not in CANARIES and cmd not in EXEMPT:
            fail.append(f"   ❌ `{cmd}` has no canary and no exemption — add a row, or say why it cannot have one")
    for cmd in list(CANARIES) + list(EXEMPT):
        if cmd not in checks:
            fail.append(f"   ❌ `{cmd}` has a row here but is not in LINT_CHECKS — remove the row or the rename")
    todo = [c for c in checks if c in CANARIES and (not only or any(o in c for o in only))]
    files = tree_files()
    with concurrent.futures.ThreadPoolExecutor(max_workers=min(8, os.cpu_count() or 2)) as pool:
        results = list(pool.map(lambda c: (c, check(c, files, keep)), todo))
    planted = 0
    for cmd, found in results:
        planted += len(CANARIES[cmd])
        for line in found:
            fail.append(f"   ❌ {cmd}: {line}")
    for line in fail:
        print(line)
    if fail:
        print("   A lint that cannot see its canary cannot see the code. Fix the lint, then the row.")
        return 1
    print(f"   ✅ {len(todo)} lints, {planted} canaries, each red when planted and green when not; "
          f"{len(EXEMPT)} exempt with a reason")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
