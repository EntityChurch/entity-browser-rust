//! The Repositories window's drawing (`crate::shell::views::repos`), with the file manager's atoms
//! (`B-131`; operator 12-15: *"use the same file components"*) in **an editor's shape** (operator
//! 12-15 (b)): with no repository open, the list of them across the window; with one open, one bar
//! (whose · which repository · which version · Refresh) above **a split**, the folders as a tree on
//! the left (`components::fm_tree_node`) and the file open on the right, filling the window's
//! height.

use std::cell::RefCell;
use std::rc::Rc;

use entity_sdk_repos::commit::CommitRead;
use entity_sdk_repos::records::CatalogRow;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::base::file_types::{group_of, Group};
use crate::i18n::t;
use crate::shell::dom::codemirror::CodeView;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::{theme, util, DomCtx};
use crate::shell::views::repos::{
    Building, Keeping, Load, Opened, Shown, State, Whose, BUILD_EVENT, KEEP_EVENT, COMPARE_EVENT, FILE_EVENT, FOLDER_EVENT, OPEN_EVENT,
    CHANGES_LIST, MORE_EVENT, REFRESH_EVENT, VERSION_EVENT, WHOSE_EVENT, WRAP_EVENT,
};

/// The key the viewer's kept frame carries: one viewer per window, whatever it shows.
const VIEWER_KEY: &str = "repos-viewer"; // i18n-ignore — a key

/// The file viewer, kept by the window across redraws: the frame the morph leaves alone ([`KEEP`]),
/// the editor in it, and what re-measures the editor when the frame changes size.
///
/// [`KEEP`]: crate::shell::dom::morph::KEEP
pub struct Viewer {
    frame: Element,
    code: CodeView,
    observer: Option<web_sys::ResizeObserver>,
    _on_resize: Closure<dyn FnMut()>,
}

impl Viewer {
    fn new() -> Result<Viewer, String> {
        let code = CodeView::new()?;
        let frame = util::create_element("div");
        util::set_attr(&frame, "style", theme::CODE_VIEW);
        util::set_attr(&frame, "data-field", "repos-viewer");
        util::set_attr(&frame, "data-key", VIEWER_KEY);
        util::set_attr(&frame, crate::shell::dom::morph::KEEP, "");
        util::append(&frame, &code.element());
        let refresh = code.refresher();
        let on_resize = Closure::wrap(Box::new(move || refresh()) as Box<dyn FnMut()>);
        let observer = web_sys::ResizeObserver::new(on_resize.as_ref().unchecked_ref()).ok();
        if let Some(o) = &observer {
            o.observe(&frame);
        }
        Ok(Viewer { frame, code, observer, _on_resize: on_resize })
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        if let Some(o) = &self.observer {
            o.disconnect();
        }
    }
}

/// The first 12 characters of an id or a hash, as every window shortens one.
fn short(id: &str) -> String {
    id.chars().take(12).collect()
}

/// `name` is how a peer is shown (`views::display_name`: the person's name for it, its label, a
/// short id), never a raw key (operator 12-15 (d): *"I called it QDesk Native … it's only showing
/// its key ID"*).
pub fn render(
    container: &Element,
    ctx: &DomCtx,
    state: &State,
    whose: &[(String, Whose)],
    name: &dyn Fn(&str) -> String,
    viewer: &Rc<RefCell<Option<Viewer>>>,
    wrap: bool,
) {
    util::clear_children(container);
    let body = util::create_element_with_class("div", "fm-wrap");
    util::set_attr(&body, "style", theme::REPOS_BODY);
    util::set_attr(&body, "data-field", "repos");
    let bar = util::create_element_with_class("div", "fm-toolbar");
    util::append(&bar, &whose_pick(ctx, state, whose, name));
    // Workflow C6: say which source answered. Live is the default and says nothing.
    if let Some(origin) = &state.origin {
        let from = util::create_element("span");
        util::set_attr(&from, "style", theme::HINT);
        util::set_text(&from, &t("repos.read_from", &[("origin", origin)]));
        util::set_attr(&from, "data-field", "repos-source");
        util::append(&bar, &from);
    }
    match &state.opened {
        None => {
            // The list is another peer's and changes with no signal here: Refresh reads it again.
            util::append(&bar, &util::create_element_with_class("span", "fm-spacer"));
            util::append(&bar, &components::button(ctx, &t("btn.refresh", &[]), ButtonKind::Secondary, REFRESH_EVENT));
            util::append(&body, &bar);
            catalog(&body, ctx, state);
        }
        Some(o) => {
            util::append(&bar, &repo_pick(ctx, state, o));
            if matches!(o.repo, Load::Ready(_)) {
                util::append(&bar, &version_pick(ctx, o, name));
                util::append(&bar, &compare_pick(ctx, o));
            }
            let spacer = util::create_element_with_class("span", "fm-spacer");
            util::append(&bar, &spacer);
            // A build is asked of the repository's peer, live: never from a publication (`B-381`).
            // Not while one is starting or its host walks it: a second would run the same step twice.
            let busy = match &o.build {
                Some(Building::Starting) => true,
                Some(Building::OnHost(s)) => s.state == entity_sdk_builds_handler::State::Walking,
                _ => false,
            };
            // ⭐ Kept on this device's B: built there, from its copy, a publication's too (`B-408`).
            let kept_on = o.kept.as_ref().and_then(Keeping::builds_on);
            if (state.origin.is_none() || kept_on.is_some()) && o.may_build() && !busy {
                let b = components::button(ctx, &t("repos.build", &[]), ButtonKind::Primary, BUILD_EVENT);
                util::set_attr(&b, "data-field", "repos-build");
                util::append(&bar, &b);
            }
            if let Some(Keeping::NotKept { keeper } | Keeping::Failed { keeper, .. }) = &o.kept {
                let b = components::button(ctx, &t("repos.keep", &[("host", &name(keeper))]), ButtonKind::Secondary, KEEP_EVENT);
                util::set_attr(&b, "data-field", "repos-keep");
                util::append(&bar, &b);
            }
            util::append(&bar, &components::button(ctx, &t("btn.refresh", &[]), ButtonKind::Secondary, REFRESH_EVENT));
            util::append(&body, &bar);
            if let Some(k) = &o.kept {
                if let Some(line) = keeping(k, &name(&state.whose), name) {
                    util::append(&body, &line);
                }
            }
            if let Some(b) = &o.build {
                util::append(&body, &building(ctx, b, &name(kept_on.unwrap_or(&state.whose))));
            }
            opened(&body, ctx, o, viewer, wrap);
        }
    }
    util::append(container, &body);
}

/// Whose repositories: this device, the native peers it manages, the peers it is connected to, and
/// the peers that publish where this deployment's registry says — in the order the model gives
/// (`ordered`), each with **how many it lists** once that is read (`B-450`).
fn whose_pick(ctx: &DomCtx, state: &State, whose: &[(String, Whose)], name: &dyn Fn(&str) -> String) -> Element {
    let labels: Vec<(String, String)> = whose
        .iter()
        .map(|(pid, w)| {
            let label = match w {
                Whose::ThisDevice => t("sysoverview.card_device", &[]),
                Whose::NativePeer | Whose::Connected => name(pid),
                Whose::Published => t("repos.published_peer", &[("peer", &name(pid))]),
            };
            let label = match state.counts.get(pid) {
                Some(Load::Ready(0)) => t("repos.whose_none", &[("peer", &label)]),
                Some(Load::Ready(n)) => crate::i18n::t_plural("repos.whose_count", *n as i64, &[("n", &n.to_string()), ("peer", &label)]),
                _ => label,
            };
            (pid.clone(), label)
        })
        .collect();
    let options: Vec<(&str, &str)> = labels.iter().map(|(p, l)| (p.as_str(), l.as_str())).collect();
    let pick = components::select_toolbar(ctx, &options, &state.whose, WHOSE_EVENT);
    util::set_attr(&pick, "aria-label", &t("repos.whose", &[]));
    util::set_attr(&pick, "data-field", "repos-whose");
    pick
}

/// ⭐ Where another publisher's repository is kept (`B-408`): said once it is, or while it is asked.
fn keeping(k: &Keeping, publisher: &str, name: &dyn Fn(&str) -> String) -> Option<Element> {
    let host = name(k.keeper());
    let line = match k {
        Keeping::Reading { .. } | Keeping::NotKept { .. } => return None,
        Keeping::Asking { .. } => components::loading(&t("repos.keeping", &[("host", &host)])),
        Keeping::Kept { .. } => components::success(&t("repos.kept_on", &[("host", &host), ("peer", publisher)])),
        Keeping::Failed { why, .. } => components::error(&t("repos.keep_failed", &[("host", &host), ("why", why)])),
    };
    util::set_attr(&line, "data-field", "repos-kept");
    Some(line)
}

/// What a build asked from here has come to (S5: an action confirms in place), with the way to watch
/// it: **Open Builds**, which follows the build's runs as they start.
fn building(ctx: &DomCtx, b: &Building, host: &str) -> Element {
    let line = match b {
        Building::Starting => components::loading(&t("repos.build_starting", &[("host", host)])),
        // ⭐ The host walks it, and says so in its record (`app/builds/started/`).
        Building::OnHost(s) => {
            use entity_sdk_builds_handler::{State, StepState};
            let n = s.steps.len().to_string();
            let count = |f: &dyn Fn(StepState) -> bool| s.steps.iter().filter(|x| f(x.state)).count().to_string();
            match s.state {
                State::Walking => {
                    let done = count(&|x| matches!(x, StepState::Ran | StepState::Reused));
                    components::loading(&t("repos.build_on_host", &[("host", host), ("done", &done), ("n", &n)]))
                }
                State::Ended => {
                    let reused = count(&|x| x == StepState::Reused);
                    components::success(&t("repos.build_ended", &[("host", host), ("n", &n), ("reused", &reused)]))
                }
                State::Failed => {
                    let why = s.why.clone().unwrap_or_default();
                    components::error(&t("repos.build_failed", &[("host", host), ("why", &why)]))
                }
            }
        }
        Building::NoBuildFile => components::notice(&t("repos.build_no_file", &[])),
        Building::Refused => components::error(&t("repos.build_refused", &[("host", host)])),
        Building::Failed(why) => components::error(&t("repos.build_failed", &[("host", host), ("why", why)])),
    };
    util::set_attr(&line, "data-field", "repos-build-state");
    if matches!(b, Building::NoBuildFile | Building::Refused) {
        return line;
    }
    let row = util::create_element_with_class("div", "fm-toolbar");
    util::append(&row, &line);
    let open = components::button_action(
        ctx,
        &t("repos.open_builds", &[]),
        ButtonKind::Secondary,
        crate::shell::action::Action::OpenWindow { type_name: crate::shell::views::builds::TYPE_NAME },
    );
    util::set_attr(&open, "data-field", "repos-open-builds");
    util::append(&row, &open);
    row
}

/// The repository open, and the others to switch to; the first choice goes back to the list.
fn repo_pick(ctx: &DomCtx, state: &State, o: &Opened) -> Element {
    let mut options: Vec<(String, String)> = vec![(String::new(), t("repos.all", &[]))];
    if let Load::Ready(Some(rows)) = &state.catalog {
        for row in rows {
            if let CatalogRow::Entry(e) = row {
                options.push((e.id.as_str().to_string(), e.name.clone().unwrap_or_else(|| e.id.as_str().to_string())));
            }
        }
    }
    if !options.iter().any(|(v, _)| v == o.id.as_str()) {
        options.push((o.id.as_str().to_string(), o.id.as_str().to_string()));
    }
    let refs: Vec<(&str, &str)> = options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    let pick = components::select_toolbar(ctx, &refs, o.id.as_str(), OPEN_EVENT);
    util::set_attr(&pick, "aria-label", &t("window.repositories", &[]));
    util::set_attr(&pick, "data-field", "repos-repo");
    pick
}

/// No repository open: the list of them, across the window, each with its description.
fn catalog(body: &Element, ctx: &DomCtx, state: &State) {
    let rows = match &state.catalog {
        Load::Loading => return util::append(body, &components::loading(&t("status.loading", &[]))),
        Load::Failed(why) => return util::append(body, &components::error(&t("repos.unreadable", &[("why", why)]))),
        Load::Ready(None) => return util::append(body, &components::empty(&t("repos.none", &[]))),
        Load::Ready(Some(rows)) if rows.is_empty() => return util::append(body, &components::empty(&t("repos.none", &[]))),
        Load::Ready(Some(rows)) => rows,
    };
    let (list, tbody) = components::file_list(&t("files.col_name", &[]), &[]);
    util::set_attr(&list, "data-key", "repos-catalog");
    util::set_attr(&list, "data-field", "repos-catalog");
    for row in rows {
        match row {
            CatalogRow::Entry(e) => {
                let row = components::file_row(
                    ctx,
                    components::FileRow {
                        group: Group::Folder,
                        name: e.name.as_deref().unwrap_or(e.id.as_str()),
                        detail: e.description.as_deref(),
                        cells: vec![],
                        open: Some((OPEN_EVENT, e.id.as_str())),
                        actions: None,
                    },
                );
                util::set_attr(&row.tr, "data-key", &format!("r|{}", e.id.as_str()));
                util::set_attr(&row.tr, "data-field", "repos-row");
                util::append(&tbody, &row.tr);
            }
            CatalogRow::Duplicated { id } => util::append(
                body,
                &components::hint_line(&format!("{id}: {}", t("repos.listed_twice", &[]))), // i18n-ignore — an id beside its sentence
            ),
            _ => util::append(body, &components::hint_line(&t("repos.row_unreadable", &[]))),
        }
    }
    util::append(body, &list);
}

/// The open repository: the tree beside the file.
fn opened(body: &Element, ctx: &DomCtx, o: &Opened, viewer: &Rc<RefCell<Option<Viewer>>>, wrap: bool) {
    match &o.repo {
        Load::Failed(why) if why.is_empty() => return util::append(body, &components::empty(&t("repos.gone", &[]))),
        Load::Failed(why) => return util::append(body, &components::error(&t("repos.unreadable", &[("why", why)]))),
        Load::Loading => return util::append(body, &components::loading(&t("status.loading", &[]))),
        Load::Ready(_) => {}
    }
    if o.version.is_none() {
        if !matches!(o.log, Load::Loading) {
            util::append(body, &components::empty(&t("repos.no_files", &[])));
        }
        return;
    }
    let split = util::create_element_with_class("div", "fm-split");
    util::set_attr(&split, "data-key", "repos-split");
    let tree = util::create_element_with_class("nav", "fm-tree");
    util::set_attr(&tree, "aria-label", &t("repos.files", &[]));
    util::set_attr(&tree, "data-field", "repos-tree");
    util::set_attr(&tree, "data-key", "repos-tree");
    let open_file = o.file.as_ref().map(|(rel, _)| rel.as_str());
    match &o.compare {
        None => folder(&tree, ctx, o, "", 0, open_file),
        Some(_) => changes(&tree, ctx, o, open_file),
    }
    util::append(&split, &tree);

    let pane = util::create_element_with_class("div", "fm-pane");
    util::set_attr(&pane, "data-key", "repos-pane");
    match &o.file {
        None => util::append(&pane, &components::hint_line(&t("repos.pick_file", &[]))),
        Some((rel, shown)) => {
            // The file's path, and beside it, when it is shown as text, whether long lines wrap.
            let head = util::create_element_with_class("div", "fm-pane-head");
            let path = util::create_element_with_class("div", "fm-pane-path");
            util::set_text(&path, rel);
            util::set_attr(&path, "data-field", "repos-path");
            util::append(&head, &path);
            if shows_text(shown) {
                let chip = components::toggle_chip(ctx, &t("repos.wrap", &[]), wrap, WRAP_EVENT, if wrap { "off" } else { "on" });
                util::set_attr(&chip, "data-field", "repos-wrap");
                util::set_attr(&chip, "aria-pressed", if wrap { "true" } else { "false" });
                util::append(&head, &chip);
            }
            util::append(&pane, &head);
            // A change is shown as its diff, coloured by CodeMirror's `diff` mode.
            let (key, name) = match &o.compare {
                None => (format!("{}:{rel}", o.version.map(|h| h.to_hex()).unwrap_or_default()), rel.clone()),
                // The current side alone, when the older one is not served: a file, not a diff.
                Some(_) if matches!(shown, Load::Ready(Shown::OlderNotServed(_))) => {
                    (format!("{}:{rel}", o.version.map(|h| h.to_hex()).unwrap_or_default()), rel.clone())
                }
                Some(c) => (format!("{}..{}:{rel}", c.against.to_hex(), o.version.map(|h| h.to_hex()).unwrap_or_default()), format!("{rel}.diff")),
            };
            file(&pane, &key, &name, shown, viewer, wrap);
        }
    }
    util::append(&split, &pane);
    util::append(body, &split);
}

/// One folder's children in the tree at `depth`, each open folder's own beneath it, as far as read.
fn folder(tree: &Element, ctx: &DomCtx, o: &Opened, at: &str, depth: usize, open_file: Option<&str>) {
    let children = match o.folders.get(at) {
        None | Some(Load::Loading) => return util::append(tree, &components::loading(&t("status.loading", &[]))),
        Some(Load::Failed(why)) => return util::append(tree, &components::error(&t("repos.unreadable", &[("why", why)]))),
        Some(Load::Ready(c)) if c.is_empty() && at.is_empty() => {
            return util::append(tree, &components::empty(&t("repos.no_files", &[])))
        }
        Some(Load::Ready(c)) => c,
    };
    // ⭐ A page at a time, per folder (12-21): one folder of a vendored tree holds hundreds.
    let (drawn, left) = o.pages.page(at, children.len());
    for c in children.iter().take(drawn) {
        let path = format!("{at}{}", c.name);
        if c.folder {
            let dir = format!("{path}/");
            let open = o.expanded.contains(&dir);
            let node = components::fm_tree_node(ctx, &c.name, depth, Group::Folder, Some(open), false, FOLDER_EVENT, &dir);
            util::set_attr(&node, "data-key", &format!("d|{dir}"));
            util::set_attr(&node, "data-field", "repos-folder-row");
            util::append(tree, &node);
            if open {
                folder(tree, ctx, o, &dir, depth + 1, open_file);
            }
        } else {
            let node = components::fm_tree_node(ctx, &c.name, depth, group_of(&c.name), None, open_file == Some(path.as_str()), FILE_EVENT, &path);
            util::set_attr(&node, "data-key", &format!("f|{path}"));
            util::set_attr(&node, "data-field", "repos-file-row");
            util::append(tree, &node);
        }
    }
    more_row(tree, ctx, left, at, depth);
}

/// The *More* under a list in the tree, indented to it.
fn more_row(tree: &Element, ctx: &DomCtx, left: usize, list: &str, depth: usize) {
    let Some(more) = components::fm_tree_more(ctx, left, depth, MORE_EVENT, list) else { return };
    util::set_attr(&more, "data-field", "repos-more");
    util::set_attr(&more, "data-key", &format!("m|{list}"));
    util::append(tree, &more);
}

/// The versions, newest first: the head, then the log's, each with who made it and its message.
fn version_pick(ctx: &DomCtx, o: &Opened, name: &dyn Fn(&str) -> String) -> Element {
    let mut options: Vec<(String, String)> = Vec::new();
    if let (Load::Ready(r), Some(head)) = (&o.repo, o.head) {
        options.push((
            head.to_hex(),
            t("repos.head", &[("branch", r.default_branch.as_str()), ("version", &short(&head.to_hex()))]),
        ));
    }
    if let Load::Ready(Some(log)) = &o.log {
        for e in &log.entries {
            let (who, message) = match &e.commit {
                Some(CommitRead::Attributed(c)) => (name(&c.author), c.message.clone().unwrap_or_default()),
                Some(CommitRead::Unattributed(c, _)) => (t("repos.unattributed", &[]), c.message.clone().unwrap_or_default()),
                Some(CommitRead::Refused(_)) => (t("repos.refused", &[]), String::new()),
                None => (t("repos.no_record", &[]), String::new()),
            };
            // A version's short hash, who made it and its message: nothing here for a locale to say.
            let label = [short(&e.version.to_hex()), who, message]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" · "); // i18n-ignore — three facts joined
            match options.iter_mut().find(|(v, _)| *v == e.version.to_hex()) {
                // The head is in the log too: one row, said both ways.
                Some((_, shown)) => *shown = format!("{shown} · {label}"), // i18n-ignore — two catalog phrases joined
                None => options.push((e.version.to_hex(), label)),
            }
        }
    }
    let selected = o.version.map(|v| v.to_hex()).unwrap_or_default();
    let refs: Vec<(&str, &str)> = options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    let pick = components::select_toolbar(ctx, &refs, &selected, VERSION_EVENT);
    util::set_attr(&pick, "aria-label", &t("apps.f_version", &[]));
    // go `-15-c` G-15c-2: the versions begin where this peer first saw the folder, not at its git history.
    util::set_attr(&pick, "title", &t("repos.history_note", &[]));
    util::set_attr(&pick, "data-field", "repos-version");
    pick
}

/// **Compare with**: every other version this window knows, newest first; the first choice stops.
fn compare_pick(ctx: &DomCtx, o: &Opened) -> Element {
    let mut options: Vec<(String, String)> = vec![(String::new(), t("repos.compare", &[]))];
    if let Load::Ready(Some(log)) = &o.log {
        for e in log.entries.iter().filter(|e| Some(e.version) != o.version) {
            let message = match &e.commit {
                Some(CommitRead::Attributed(c)) | Some(CommitRead::Unattributed(c, _)) => c.message.clone().unwrap_or_default(),
                _ => String::new(),
            };
            let label = [short(&e.version.to_hex()), message].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · "); // i18n-ignore — two facts joined
            options.push((e.version.to_hex(), label));
        }
    }
    let selected = o.compare.as_ref().map(|c| c.against.to_hex()).unwrap_or_default();
    let refs: Vec<(&str, &str)> = options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    let pick = components::select_toolbar(ctx, &refs, &selected, COMPARE_EVENT);
    util::set_attr(&pick, "aria-label", &t("repos.compare", &[]));
    util::set_attr(&pick, "data-field", "repos-compare");
    pick
}

/// While comparing: the paths that differ, `+` added, `-` removed, `~` changed, each opening its diff.
fn changes(tree: &Element, ctx: &DomCtx, o: &Opened, open_file: Option<&str>) {
    use entity_sdk_repos::diff::Change;
    let Some(c) = &o.compare else { return };
    if let (Load::Failed(why), _) | (_, Load::Failed(why)) = &c.sides {
        return util::append(tree, &components::error(&t("repos.unreadable", &[("why", why)])));
    }
    let Some(changes) = c.changes() else {
        return util::append(tree, &components::loading(&t("status.loading", &[])));
    };
    if changes.is_empty() {
        return util::append(tree, &components::empty(&t("repos.no_changes", &[])));
    }
    let (drawn, left) = o.pages.page(CHANGES_LIST, changes.len());
    for (rel, change) in changes.iter().take(drawn) {
        let mark = match change {
            Change::Added(_) => "+",
            Change::Removed(_) => "-",
            Change::Changed { .. } => "~",
        };
        let label = format!("{mark} {rel}"); // i18n-ignore — a diff mark beside a path
        let node = components::fm_tree_node(ctx, &label, 0, group_of(rel), None, open_file == Some(rel.as_str()), FILE_EVENT, rel);
        util::set_attr(&node, "data-key", &format!("c|{rel}"));
        util::set_attr(&node, "data-field", "repos-change-row");
        util::append(tree, &node);
    }
    more_row(tree, ctx, left, CHANGES_LIST, 0);
}

/// Will [`file`] put the viewer up: text, or the current side of a change whose older one is not
/// served.
fn shows_text(shown: &Load<Shown>) -> bool {
    matches!(shown, Load::Ready(Shown::Text(_) | Shown::OlderNotServed(Some(_))))
}

/// The file open: its words when it is not text, else the viewer.
fn file(main: &Element, key: &str, rel: &str, shown: &Load<Shown>, viewer: &Rc<RefCell<Option<Viewer>>>, wrap: bool) {
    let text = match shown {
        Load::Loading => return util::append(main, &components::loading(&t("status.loading", &[]))),
        Load::Failed(why) if why.is_empty() => return util::append(main, &components::empty(&t("repos.gone_file", &[]))),
        Load::Failed(why) => return util::append(main, &components::error(&t("repos.unreadable", &[("why", why)]))),
        Load::Ready(Shown::Binary(n)) => {
            return util::append(main, &components::notice(&t("repos.binary", &[("bytes", &n.to_string())])))
        }
        Load::Ready(Shown::TooLarge(n)) => {
            return util::append(main, &components::notice(&t("repos.too_large", &[("bytes", &n.to_string())])))
        }
        Load::Ready(Shown::Link(target)) => {
            return util::append(main, &components::notice(&t("repos.kind_link", &[("target", target)])))
        }
        Load::Ready(Shown::TooDifferent) => return util::append(main, &components::notice(&t("repos.too_different", &[]))),
        Load::Ready(Shown::Text(text)) => text,
        Load::Ready(Shown::OlderNotServed(now)) => {
            util::append(main, &components::notice(&t("repos.older_not_served", &[])));
            match now {
                Some(text) => {
                    util::append(main, &components::hint_line(&t("repos.current_below", &[])));
                    text
                }
                None => return,
            }
        }
    };
    let mut held = viewer.borrow_mut();
    if held.is_none() {
        match Viewer::new() {
            Ok(v) => *held = Some(v),
            Err(why) => return util::append(main, &components::error(&t("repos.viewer_failed", &[("why", &why)]))),
        }
    }
    let v = held.as_mut().expect("just set");
    let name = rel.rsplit('/').next().unwrap_or(rel);
    v.code.show(key, name, text);
    v.code.set_wrap(wrap);
    if v.frame.is_connected() {
        // On the page already: an empty kept twin, which the redraw leaves as the live one is.
        let twin = util::create_element("div");
        util::set_attr(&twin, "data-key", VIEWER_KEY);
        util::set_attr(&twin, crate::shell::dom::morph::KEEP, "");
        util::append(main, &twin);
    } else {
        util::append(main, &v.frame);
        v.code.placed();
    }
}
