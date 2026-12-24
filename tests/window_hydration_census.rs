//! Window-state hydration census — AP41's class gate, mechanized.
//!
//! # The question this exists to answer
//!
//! *"If we add a new window model, how do we know it is protected?"*
//!
//! Before this file the answer was **we don't**. `WindowView::hydrate_durable`
//! is called by `WindowManager::spawn` for every window, which makes the *call*
//! structural — but its default is a no-op, so a new window that reads its
//! persisted state at construction and keeps the result gets no protection at
//! all unless its author happens to know to override the hook. That is AP44's
//! shape one level up: correctness that every future author has to remember.
//!
//! AP44's own rule says what to do about it: **if you cannot make it
//! structural, make the census fail.** This is the census, and it is the same
//! instrument AP42 landed on after getting its own census wrong —
//! `window_state_path` is what makes a surface exposed, *not* the spelling of
//! its state type, and the table asserts its own length so an omission fails
//! instead of passing quietly.
//!
//! # What it checks
//!
//! Every directory under `src/shell/views/` whose sources mention `window_state_path`
//! persists per-window state, and therefore has to answer one question: **when
//! the construction-time read comes back empty for reasons of timing rather
//! than of truth, what corrects it?** There are exactly two acceptable answers,
//! and each is asserted rather than taken on the table's word:
//!
//! * [`Care::Hydrates`] — it overrides `hydrate_durable`. Asserted by the
//!   presence of `fn hydrate_durable` in that directory.
//! * [`Care::ReReads`] — it never retains, because it reads the tree afresh
//!   every time it needs the value (the `SettingsModel` shape: self-healing,
//!   because the next frame's read is authoritative). Asserted by the presence
//!   of the named accessor **and the absence of a `fn initialize`**, which is
//!   this codebase's marker for a cached construction read.
//!
//! # Why the axis is RETENTION, not persistence — measured 2026-08-31
//!
//! Eleven window surfaces persisted state; only **eight** were ever in AP41's
//! inventory, and the difference is not arbitrary. `theme_editor`, `games` and
//! `programs` persist per-window state and are *not* in the class, because each
//! reads through a per-call accessor (`read_state`, `view_state`, and an inline
//! read inside `render_dom`) instead of caching into a field at construction.
//! A cold read that answers nothing is corrected by the next frame.
//!
//! **Fourteen and eleven as of 2026-10-29** (B-50) — `access_log`, `files` and
//! `system_monitor` each started persisting a choice the user makes with a
//! control, and each joined the retaining class. The numbers here are a record
//! of two measurements, not a budget: the table below is the thing that is
//! checked, and it asserts its own length.
//!
//! **That is a property of today's code, not a guarantee** — nothing stops
//! someone turning `games::view_state` into a cached field for a frame budget,
//! and the moment they do, `games` joins the class silently. Which is the
//! second reason this file exists: the `ReReads` rows are pinned, so making one
//! of them retain turns this test red instead of shipping.
//!
//! [AP41, AP42, AP44, D15, `window.rs` `WindowView::hydrate_durable`,
//!  `tests/escape_hatch_budget.rs` (the same instrument, for the arm hatches)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How a window surface that persists per-window state stays correct when the
/// construction-time read is empty for reasons of timing.
#[derive(Debug, Clone, Copy)]
enum Care {
    /// Overrides `WindowView::hydrate_durable` — an authoritative,
    /// subscription-independent read corrects the cold one (AP41's repair).
    Hydrates,
    /// Never retains: reads the tree afresh every time, so there is nothing to
    /// correct. Carries the accessor's name so the claim is checkable.
    ReReads(&'static str),
}

/// **Every** `src/shell/views/` surface that persists per-window state, and what
/// keeps it correct. A new window persisting state is not in this table and
/// therefore fails — which is the entire point.
///
/// Adding a row is a decision, not a formality: pick `Hydrates` and override
/// the hook, or pick `ReReads` and be sure the surface genuinely re-reads. Do
/// not add a row to make a red test green.
const CARE: &[(&str, Care)] = &[
    // -- The AP41 class: `initialize` caches a construction read. -----------
    ("chain_trace", Care::Hydrates),
    ("chat", Care::Hydrates),
    ("content_site", Care::Hydrates),
    ("entity_tree", Care::Hydrates),
    ("execute_console", Care::Hydrates),
    ("knowledge_base", Care::Hydrates),
    ("peer_connections", Care::Hydrates),
    ("query_console", Care::Hydrates),
    ("shell", Care::Hydrates),
    // B-50, 2026-10-29 — three surfaces that held user choices in Rust struct
    // fields and lost them on every reload. They joined the class rather than
    // the `ReReads` group **on purpose**: each one's state is driven by a
    // control the user operates directly, and a surface rendered from the tree
    // puts the Worker arm's write round-trip between a click and its effect —
    // so the control snaps back while the write is in flight, and shows as dead
    // if it never lands. Rendering from memory and recording to the tree is the
    // trade these three want; `games`/`programs` keep theirs.
    ("access_log", Care::Hydrates),
    ("files", Care::Hydrates),
    ("system_monitor", Care::Hydrates),
    // `B-391`, 12-18: the User Guide's page — a control the person operates (a card, a way back), so it renders
    // from memory and records to the tree, for the reason the three above give.
    ("guide", Care::Hydrates),
    // -- Self-healing: re-read per use, so a cold read costs one frame. -----
    ("games", Care::ReReads("view_state")),
    ("programs", Care::ReReads("render_dom")),
    ("theme_editor", Care::ReReads("read_state")),
];

fn views_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/views")
}

/// Every `src/shell/views/<surface>/` directory, mapped to the concatenated text of
/// its own `.rs` files. Immediate children only: a surface is a directory, and
/// a nested helper module belongs to the surface that contains it.
fn surface_sources() -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for entry in std::fs::read_dir(views_dir()).expect("read_dir src/shell/views") {
        let path = entry.expect("dir entry").path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .expect("dir name")
            .to_string_lossy()
            .to_string();
        let mut body = String::new();
        let mut stack = vec![path];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("read_dir surface") {
                let p = e.expect("dir entry").path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
                    body.push_str(&std::fs::read_to_string(&p).expect("read source"));
                    body.push('\n');
                }
            }
        }
        out.insert(name, body);
    }
    out
}

/// Strip `//`-comment tails so a doc comment naming a symbol does not read as a
/// definition. Crude and deliberately so.
///
/// ⚠ **This doc used to say "the two false positives this census can actually
/// produce" and name them. A third arrived the next time somebody added a
/// window** — `views/feed` mentions `window_state_path` twice in its module
/// docs, both times to say it deliberately does *not* persist window state, and
/// [`persisting_surfaces`] was the one caller that had not been routed through
/// here. So the census demanded a hydration classification from a surface whose
/// prose said it had no state to classify, which is AP29 (**a gate that counts
/// prose**) in its expensive direction: a false positive that can only be
/// silenced by lying to the table.
///
/// ***An enumeration of the false positives a check can produce is a claim about
/// code nobody has written yet.*** The fix is not another name on the list; it is
/// that every predicate over a surface's source reads code, and
/// `a_surface_that_only_MENTIONS_the_path_in_prose_is_not_persisting` is what
/// keeps it that way.
fn code_only(body: &str) -> String {
    body.lines()
        .map(|l| match l.find("//") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The bodies of this surface's `impl WindowView for …` blocks, and **only**
/// those.
///
/// # This function exists because the first version of this gate had a false
/// negative, and an accident caught it rather than a falsification
///
/// The check was "does any source in this directory contain
/// `fn hydrate_durable`". `query_console`'s trait override was then deleted by
/// mistake — and the census stayed **green**, because its `model.rs` carries a
/// `#[cfg(test)] pub async fn hydrate_durable` test helper of the same name.
/// The gate was answering *"does this directory mention the function"* when the
/// question is *"does this window type override the trait method"*.
///
/// That is AP42's lesson repeating one file over: **falsify the gate, not just
/// the fix** — and it is why `every_hydrating_surface_actually_overrides_the_hook`
/// now carries a self-check (`the_override_check_does_not_match_a_helper_of_the_same_name`)
/// that proves this narrowing is load-bearing.
///
/// Relies on rustfmt's layout: an `impl` block ends at a `}` in column 0. That
/// is a real coupling, and it is why the self-check below exists rather than
/// this being trusted on its shape.
fn window_view_impls(body: &str) -> String {
    let code = code_only(body);
    let mut out = String::new();
    let mut rest = code.as_str();
    while let Some(start) = rest.find("impl WindowView for ") {
        let block = &rest[start..];
        let end = block.find("\n}").map(|i| i + 2).unwrap_or(block.len());
        out.push_str(&block[..end]);
        out.push('\n');
        rest = &block[end..];
    }
    out
}

/// The census: surfaces that persist per-window state. `window_state_path` is
/// the instrument, per AP42 — the *path* is what makes a surface exposed, not
/// the spelling of its state type. A literal grep for the type string missed
/// three surfaces the last time this was counted by hand.
fn persisting_surfaces() -> BTreeSet<String> {
    surface_sources()
        .into_iter()
        .filter(|(_, body)| persists(body))
        .map(|(name, _)| name)
        .collect()
}

/// Does this surface's **code** — never its prose — write per-window state?
///
/// Split out so it can be falsified directly; see [`code_only`] for the false
/// positive that made the `code_only` call here load-bearing.
fn persists(body: &str) -> bool {
    let code = code_only(body);
    // `WindowState::for_window` is `window_state_path` behind the typed wrapper
    // (`shell::windowing::window_state`); keyed on one spelling, the census went
    // blind to the first window that moved onto it (measured, theme_editor).
    code.contains("window_state_path") || code.contains("WindowState::for_window")
}

#[test]
fn every_window_that_persists_state_is_classified_for_durable_hydration() {
    let census = persisting_surfaces();
    let table: BTreeSet<String> = CARE.iter().map(|(n, _)| n.to_string()).collect();

    let unclassified: Vec<_> = census.difference(&table).collect();
    assert!(
        unclassified.is_empty(),
        "these window surfaces persist per-window state but are not classified in CARE: {unclassified:?}\n\
         \n\
         A surface that writes to `window_state_path` reads it back somewhere, and that read is \
         empty on the Worker arm and racy on Direct-IDB (AP41). Decide which it is:\n\
         \n\
           Care::Hydrates          — override `WindowView::hydrate_durable` and correct the cold \
         read with `get_entity_async`. Mind the three traps: an errored round-trip is not an \
         answer, a change landing during the await is newer than it, and if the struct holds \
         session-only fields you must MERGE rather than assign.\n\
           Care::ReReads(\"fn\")     — only if the surface genuinely re-reads the tree every time \
         it needs the value, and therefore caches nothing to be wrong about."
    );

    let stale: Vec<_> = table.difference(&census).collect();
    assert!(
        stale.is_empty(),
        "CARE names surfaces that no longer persist per-window state: {stale:?} — \
         drop the rows rather than leaving the census overstated"
    );

    // Asserted so a forgotten row fails instead of passing quietly. AP42's
    // matrix earned this line: a falsification there FAILED to red because the
    // check silently skipped a case, and a length assertion is what caught it.
    assert_eq!(
        CARE.len(),
        census.len(),
        "the table and the census must be the same size"
    );
}

#[test]
fn every_hydrating_surface_actually_overrides_the_hook() {
    let sources = surface_sources();
    let mut missing = Vec::new();
    for (name, care) in CARE {
        let Care::Hydrates = care else { continue };
        let body = sources.get(*name).unwrap_or_else(|| {
            panic!("CARE names `{name}`, which is not a directory under src/shell/views/")
        });
        // The trait impl specifically — NOT the directory. See
        // `window_view_impls` for the false negative that taught this.
        if !window_view_impls(body).contains("fn hydrate_durable") {
            missing.push(*name);
        }
    }
    assert!(
        missing.is_empty(),
        "classified `Care::Hydrates` but their `impl WindowView` blocks contain no \
         `fn hydrate_durable`: {missing:?} — the hook's default is a no-op, so an \
         un-overridden surface silently keeps whatever its cold read happened to return (AP41)"
    );
}

/// The gate's own falsifier, landed rather than performed once by hand.
///
/// `every_hydrating_surface_actually_overrides_the_hook` is only meaningful if
/// its search is scoped to the trait impl. Scoped to the directory it passes on
/// a surface with no override at all, because several models carry a
/// `#[cfg(test)] pub async fn hydrate_durable` helper — which is exactly how
/// the first version of this file went green on a genuinely broken tree.
///
/// **The self-check for [`persists`], and it is a two-way falsifier.**
///
/// A surface that only *talks about* `window_state_path` — to say it does not
/// use one — must not be counted as persisting, and a surface that actually
/// writes to one must still be. Without the first half this census demands a
/// hydration classification from a window with no state, which can only be
/// satisfied by putting a false row in the table; without the second it stops
/// being a census at all.
///
/// This exists because the real thing happened: `views/feed` was flagged on its
/// own module documentation. See [`code_only`].
#[test]
fn a_surface_that_only_mentions_the_path_in_prose_is_not_persisting() {
    let prose_only = r#"
//! This window persists no state, and never touches `window_state_path`.
/// Who you follow is app-scoped; see `window_state_path` for what this is not.
fn render() {}
"#;
    assert!(
        !persists(prose_only),
        "a doc comment explaining that a surface has no window state is not window state"
    );

    let real = r#"
fn persist(&self) {
    let path = crate::app_paths::window_state_path(APP_ID, &self.peer_id, self.window_id);
}
"#;
    assert!(persists(real), "and a surface that really writes one is still counted");

    let typed = r#"
fn state(&self) -> WindowState<MyState> {
    crate::shell::windowing::window_state::WindowState::for_window(&self.peer_id, self.window_id)
}
"#;
    assert!(persists(typed), "a surface on the typed wrapper persists per-window state too");

    // The mixed case is the one that decides the predicate is not just
    // "ignore anything after the first //": prose ABOVE real code must not
    // hide the code.
    let both = format!("{prose_only}\n{real}");
    assert!(persists(&both), "prose must not mask a real write below it");
}

/// This asserts the narrowing does work: a synthetic source with the helper but
/// no override must NOT read as overridden.
#[test]
fn the_override_check_does_not_match_a_helper_of_the_same_name() {
    let helper_only = r#"
impl SomethingElse for Window {
    #[cfg(test)]
    pub async fn hydrate_durable(&self, peers: &Peers) -> Hydration { todo!() }
}

impl WindowView for Window {
    fn title(&self) -> String { String::new() }
}
"#;
    assert!(
        !window_view_impls(helper_only).contains("fn hydrate_durable"),
        "a same-named helper OUTSIDE the trait impl must not read as an override — \
         if this fails, `every_hydrating_surface_actually_overrides_the_hook` is vacuous \
         and will stay green on a window that has no hook at all"
    );

    let real_override = r#"
impl WindowView for Window {
    fn title(&self) -> String { String::new() }
    fn hydrate_durable(&self, _peers: &Peers) {}
}
"#;
    assert!(
        window_view_impls(real_override).contains("fn hydrate_durable"),
        "a real override must be found — otherwise the check is vacuous the other way \
         and every surface reads as missing"
    );
}

#[test]
fn every_re_reading_surface_still_re_reads() {
    let sources = surface_sources();
    let mut broken = Vec::new();
    for (name, care) in CARE {
        let Care::ReReads(accessor) = care else {
            continue;
        };
        let body = code_only(sources.get(*name).unwrap_or_else(|| {
            panic!("CARE names `{name}`, which is not a directory under src/shell/views/")
        }));
        if !body.contains(&format!("fn {accessor}")) {
            broken.push(format!("{name}: no `fn {accessor}` — the named accessor is gone"));
        }
        // `fn initialize` is this codebase's marker for a cached construction
        // read: it is the entry point all eight AP41 models share, and the
        // three self-healing surfaces have none. A surface that grows one has
        // almost certainly started retaining, and needs re-classifying rather
        // than a wider pattern here.
        if body.contains("fn initialize") {
            broken.push(format!(
                "{name}: gained a `fn initialize` — it may now RETAIN a construction read. \
                 Re-classify as `Care::Hydrates` and override the hook, or confirm it still \
                 re-reads and widen this check with a reason"
            ));
        }
    }
    assert!(
        broken.is_empty(),
        "surfaces claiming to re-read no longer look like they do: {broken:#?}"
    );
}

/// **B-24 — a surface that CACHES a resolved PEER owes the phase-2 re-ask.**
///
/// `hydrate_durable` answers *"what did the tree have for me"* once, at
/// construction. It is not enough for a peer id: on the boot that first reads a
/// **declared** succession, `peer_supersession::adopt_declared` installs the
/// record in phase 2, long after every surface has hydrated — so a surface that
/// resolved correctly against an empty map is now pointed at a retired
/// publisher and nothing re-asks. `WindowView::repoint_after_supersession` is
/// the second ask, and this is its roster.
///
/// # The instrument, and the narrowing that `games` forced
///
/// `peer_supersession::resolve` is the marker for *touching* a supersession —
/// not a type name, the same way `window_state_path` is the marker for
/// persistence above (AP42). But **resolving is not caching**, and the first
/// version of this gate conflated them: it red on `games`, which calls `resolve`
/// only to name the successor in a *log line* and which re-reads its state per
/// use (`CARE` classifies it `ReReads("view_state")`). A surface that re-reads
/// holds nothing stale to correct, so demanding the hook of it would be
/// ceremony — and a hook added to satisfy a gate is worse than no gate.
///
/// So the roster is the intersection: **resolves a peer AND caches a
/// construction read** (`Care::Hydrates`). That makes this gate lean on CARE's
/// classification, which is deliberate rather than convenient —
/// `every_re_reading_surface_still_re_reads` is what keeps a `ReReads` row
/// honest, so a surface cannot escape this gate by being mislabelled without
/// reddening that one.
#[test]
fn every_surface_that_caches_a_resolved_peer_takes_the_phase_2_re_ask() {
    let hydrating: BTreeSet<&str> = CARE
        .iter()
        .filter(|(_, care)| matches!(care, Care::Hydrates))
        .map(|(n, _)| *n)
        .collect();

    let mut missing = Vec::new();
    let mut roster = Vec::new();
    let mut resolves_but_rereads = Vec::new();
    for (name, body) in surface_sources() {
        if !code_only(&body).contains("peer_supersession::resolve") {
            continue;
        }
        if !hydrating.contains(name.as_str()) {
            resolves_but_rereads.push(name);
            continue;
        }
        roster.push(name.clone());
        if !window_view_impls(&body).contains("fn repoint_after_supersession") {
            missing.push(name);
        }
    }
    assert!(
        !roster.is_empty(),
        "no HYDRATING surface under src/shell/views/ resolves a stored peer any more. Either the \
         supersession resolve moved out of the view layer — in which case this gate must follow \
         it — or the instrument has gone stale and is now reporting a clean sweep of nothing, \
         which is the vacuity every other row in this file guards against"
    );
    assert!(
        missing.is_empty(),
        "these surfaces cache a resolved peer id but do not override \
         `WindowView::repoint_after_supersession`: {missing:?}\n\
         \n\
         Resolving at the decode point is only correct if the map is already populated. It is \
         not, on the boot that first reads a DECLARED succession: `adopt_declared` writes the \
         record in phase 2, after every surface has hydrated, and `boot_load`'s corrective \
         re-point is gated on `config_was_absent || adopted_identity` — neither of which a \
         declaration that leaves the home alone sets. Without the override the surface stays on \
         a retired publisher for the whole load, showing its cached copy under a notice saying \
         the publisher REMOVED the site, while the successor is serving it (B-24).\n\
         \n\
         An override owes an in-memory re-point AND a repaint, and must NOT write to the tree \
         — see the trait method's doc comment."
    );
    println!(
        "  caches a resolved peer, takes the re-ask: {roster:?}; \
         resolves but re-reads (no hook owed): {resolves_but_rereads:?}"
    );
}
