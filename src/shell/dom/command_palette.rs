//! **The command palette's DOM** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §4b). Alt+K opens a search over
//! every command the registry holds; what it offers, how a query narrows it and what Enter does are
//! `crate::shell::command_palette` (pure, tested natively). Running a line is the app's (`Action::PaletteRun`,
//! `crate::shell::app::palette`), so this file only shows and asks.
//!
//! Built once with the renderer and never rebuilt: its listeners live as long as it does, in a vector no rebuild
//! clears. The rows are re-drawn on each keystroke, so they carry no listener of their own — one click listener on
//! the list reads the row's `data-index`.
//!
//! ⚠ `.command-palette` is the sidebar **menu**'s older class; this face is `.cmd-palette`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlInputElement, KeyboardEvent};

use crate::base::ids::RepaintFn;
use crate::base::inbox::Inbox;
use crate::shell::action::Action;
use crate::shell::command_palette::{Outcome, Palette};
use crate::shell::dom::{components, util};
use crate::shell::views::shell::output::ScrollbackEntry;
use crate::shell::windowing::window::ClosureVec;
use entity_shell::Effect;

/// The palette's elements and its state. Cheap to clone: every field is a handle.
#[derive(Clone)]
pub struct PaletteFace {
    overlay: Element,
    input: HtmlInputElement,
    ask: Element,
    list: Element,
    output: Element,
    /// ⭐ *Open in Shell* (operator 12-21): under the output, shown once there is something to take there — a
    /// line's output, or a line that runs only in a Shell. Shows the session the palette runs in, in a Shell.
    to_shell: Element,
    /// The line that runs only in a Shell, while the palette says so: *Open in Shell* puts it at the Shell's prompt.
    offered: Rc<RefCell<Option<String>>>,
    /// `Some` while open; built fresh at each open, so the catalog is never stale.
    state: Rc<RefCell<Option<Palette>>>,
    inbox: Inbox<Action>,
    repaint: RepaintFn,
}

/// The window catalog the palette expands `open` over: each window's type name, with its title in the person's
/// language and its description line, so a search in their language finds it.
fn catalog() -> Vec<(&'static str, Option<String>)> {
    crate::shell::views::shell::model::window_types()
        .iter()
        .map(|name| {
            let title = crate::i18n::window_title(name);
            let about = crate::i18n::window_description(name).unwrap_or_default();
            let line = match (title != *name, about.is_empty()) {
                (true, true) => title,
                (true, false) => format!("{title} · {about}"),
                (false, _) => about,
            };
            (*name, Some(line))
        })
        .collect()
}

/// **The top bar's palette button** (`#palette-toggle`, light DOM in `index.html`, beside the site toggle): the
/// palette for a person with no Alt key — a phone — or who does not know the key. An icon with the palette's
/// translated name and its key as the accessible name; a click toggles, as Alt+K does.
pub fn wire_top_bar_button(face: &PaletteFace, closures: &ClosureVec) {
    let Some(btn) = util::get_element_by_id("palette-toggle") else { return };
    let name = format!("{} (Alt+K)", crate::i18n::t("palette.title", &[])); // i18n-ignore — a key name
    util::set_attr(&btn, "aria-label", &name);
    util::set_attr(&btn, "title", &name);
    util::clear_children(&btn);
    util::append(&btn, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Commands));
    let f = face.clone();
    util::listen(&btn, "click", move |_| f.toggle(), closures);
}

/// **The top bar's bell** (`#notice-bell`, light DOM in `index.html`): the notification centre's button
/// (toolset model §6, ruled 12-17 (o)). The centre is a native popover the bell targets, so there is no listener
/// here — only the icon, its translated name and the centre's title. Beside the palette's button because both are
/// the top bar's right-hand group; the entries are `crate::adapters::browser::notice_centre`'s.
pub fn wire_bell() {
    let name = crate::i18n::t("notice.centre", &[]);
    if let Some(title) = util::get_element_by_id("notice-centre-title") {
        util::set_text(&title, &name);
    }
    let Some(btn) = util::get_element_by_id("notice-bell") else { return };
    util::set_attr(&btn, "aria-label", &name);
    util::set_attr(&btn, "title", &name);
    util::clear_children(&btn);
    util::append(&btn, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Bell));
}

/// **The top bar's User Guide button** (`#guide-toggle`, beside the bell — ruled 12-17 (o); toolset model §5): an
/// icon and the words *User Guide*, because the operator asked for a button that says so. A press shows the open
/// Guide or opens one (`Action::OpenWindow`), the same as the menu.
pub fn wire_guide_button(inbox: Inbox<Action>, repaint: RepaintFn, closures: &ClosureVec) {
    let Some(btn) = util::get_element_by_id("guide-toggle") else { return };
    let name = crate::i18n::window_title(crate::shell::views::guide::TYPE_NAME);
    util::set_attr(&btn, "aria-label", &name);
    util::set_attr(&btn, "title", &name);
    util::clear_children(&btn);
    util::append(&btn, &crate::shell::dom::icons::tool_icon(crate::shell::dom::icons::Tool::Guide));
    let label = util::create_element("span");
    util::set_text(&label, &name);
    util::append(&btn, &label);
    util::listen(
        &btn,
        "click",
        move |_| {
            inbox.push(Action::OpenWindow { type_name: crate::shell::views::guide::TYPE_NAME });
            repaint();
        },
        closures,
    );
}

impl PaletteFace {
    /// Make the palette's elements under `root`, hidden, and attach its listeners into `closures`.
    pub fn build(root: &Element, inbox: Inbox<Action>, repaint: RepaintFn, closures: &ClosureVec) -> Self {
        let title = crate::i18n::t("palette.title", &[]);
        let overlay = util::create_element_with_class("div", "cmd-palette");
        util::set_attr(&overlay, "role", "dialog");
        util::set_attr(&overlay, "aria-modal", "true");
        util::set_attr(&overlay, "aria-label", &title);
        let panel = util::create_element_with_class("div", "cmd-palette-box");
        let input = components::search_input(&crate::i18n::t("palette.placeholder", &[]), &title);
        util::set_attr(&input, "data-field", "palette-input");
        let ask = util::create_element_with_class("div", "cmd-palette-ask");
        util::set_attr(&ask, "role", "status");
        util::set_attr(&ask, "aria-live", "polite");
        let list = util::create_element_with_class("ul", "cmd-palette-list");
        util::set_attr(&list, "role", "listbox");
        util::set_attr(&list, "aria-label", &title);
        let output = util::create_element_with_class("pre", "cmd-palette-output");
        util::set_attr(&output, "data-field", "palette-output");
        util::append(&panel, &input);
        util::append(&panel, &ask);
        let to_shell = components::button_el(&crate::i18n::t("palette.open_in_shell", &[]), components::ButtonKind::Small);
        util::set_attr(&to_shell, "data-field", "palette-open-in-shell");
        util::set_attr(&to_shell, "class", "cmd-palette-to-shell");
        util::set_attr(&to_shell, "hidden", "");
        util::append(&panel, &list);
        util::append(&panel, &output);
        util::append(&panel, &to_shell);
        util::append(&overlay, &panel);
        util::append(root, &overlay);

        let face = Self {
            overlay: overlay.clone(),
            input: input.clone(),
            ask,
            list: list.clone(),
            output,
            to_shell: to_shell.clone(),
            offered: Rc::new(RefCell::new(None)),
            state: Rc::new(RefCell::new(None)),
            inbox,
            repaint,
        };
        {
            let f = face.clone();
            util::listen(
                &input,
                "input",
                move |_| {
                    if let Some(p) = f.state.borrow_mut().as_mut() {
                        p.set_query(&f.input.value());
                    }
                    // A line offered for the Shell is the one the palette refused; typing moves on from it. What
                    // the last run printed stays, and so does the button that takes it there.
                    if f.offered.borrow_mut().take().is_some() && f.output.inner_html().is_empty() {
                        f.set_to_shell(false);
                    }
                    f.render();
                },
                closures,
            );
        }
        {
            let f = face.clone();
            util::listen(
                &input,
                "keydown",
                move |ev| {
                    let Some(k) = ev.dyn_ref::<KeyboardEvent>() else { return };
                    match k.key().as_str() {
                        "ArrowDown" | "ArrowUp" => {
                            ev.prevent_default();
                            if let Some(p) = f.state.borrow_mut().as_mut() {
                                p.step(k.key() == "ArrowDown");
                            }
                            f.render();
                        }
                        "Enter" => {
                            ev.prevent_default();
                            f.enter();
                        }
                        "Escape" => {
                            ev.prevent_default();
                            ev.stop_propagation();
                            let close = f.state.borrow_mut().as_mut().is_none_or(Palette::escape);
                            if close {
                                f.close();
                            } else {
                                f.render();
                            }
                        }
                        _ => {}
                    }
                },
                closures,
            );
        }
        {
            let f = face.clone();
            util::listen(
                &list,
                "click",
                move |ev| {
                    let index = ev
                        .target()
                        .and_then(|t| t.dyn_into::<Element>().ok())
                        .and_then(|el| el.closest("[data-index]").ok().flatten())
                        .and_then(|row| row.get_attribute("data-index"))
                        .and_then(|i| i.parse::<usize>().ok());
                    let Some(i) = index else { return };
                    if let Some(p) = f.state.borrow_mut().as_mut() {
                        p.select(i);
                    }
                    f.enter();
                    util::focus_in_place(&f.input);
                },
                closures,
            );
        }
        {
            let f = face.clone();
            util::listen(
                &to_shell,
                "click",
                move |_| {
                    let line = f.offered.borrow_mut().take();
                    tracing::info!(offered = line.is_some(), "palette: open in shell");
                    f.close();
                    f.inbox.push(Action::OpenInShell { line });
                    (f.repaint)();
                },
                closures,
            );
        }
        {
            // A click on the dimmed backdrop (not the box) closes it, as a dialog's does.
            let f = face.clone();
            let backdrop = overlay.clone();
            util::listen(
                &overlay,
                "click",
                move |ev| {
                    let on_backdrop = ev.target().and_then(|t| t.dyn_into::<Element>().ok()).is_some_and(|t| t == backdrop);
                    if on_backdrop {
                        f.close();
                    }
                },
                closures,
            );
        }
        face
    }

    pub fn is_open(&self) -> bool {
        self.state.borrow().is_some()
    }

    /// Alt+K: open, or close when open.
    pub fn toggle(&self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        let registry = crate::shell::views::shell::model::registry();
        *self.state.borrow_mut() = Some(Palette::new(registry, &catalog()));
        self.input.set_value("");
        self.output.set_inner_html("");
        self.set_to_shell(false);
        util::set_attr(&self.overlay, "data-open", "");
        self.render();
        util::focus_in_place(&self.input);
        // The app reads the palette's peer's composition and hands it back (`set_bound`), so an entry whose
        // handler that peer lacks is marked.
        self.inbox.push(Action::PaletteOpened);
        (self.repaint)();
        tracing::info!("palette: opened");
    }

    pub fn close(&self) {
        *self.state.borrow_mut() = None;
        self.overlay.remove_attribute("data-open").ok();
        self.output.set_inner_html("");
        self.set_to_shell(false);
        util::set_text(&self.ask, "");
    }

    /// Show or hide *Open in Shell*. Hidden, it forgets the offered line.
    fn set_to_shell(&self, shown: bool) {
        if shown {
            self.to_shell.remove_attribute("hidden").ok();
        } else {
            util::set_attr(&self.to_shell, "hidden", "");
            self.offered.borrow_mut().take();
        }
    }

    /// The binding paths the palette's peer has installed, read when it opened. A palette closed (or re-opened)
    /// meanwhile drops nothing: a fresh open asks again, and this marks whatever is open now.
    pub fn set_bound(&self, bindings: Vec<String>) {
        if let Some(p) = self.state.borrow_mut().as_mut() {
            p.set_bound(bindings);
        }
        self.render();
    }

    /// What the app's runner says the last line produced. A run that only queued a follow-up (an opened window)
    /// closes the palette; a closed palette is never re-opened by a late result.
    pub fn show(&self, rows: &[Arc<ScrollbackEntry>], close: bool) {
        if !self.is_open() {
            return;
        }
        if close {
            self.close();
            return;
        }
        self.output.set_inner_html(&crate::shell::dom::shell::scrollback_html(rows));
        util::schedule_scroll_to_bottom(&self.output);
        self.set_to_shell(true);
    }

    fn enter(&self) {
        let outcome = match self.state.borrow_mut().as_mut() {
            Some(p) => p.enter(),
            None => return,
        };
        match outcome {
            Outcome::Run(line) => {
                tracing::info!(line, "palette: run");
                self.inbox.push(Action::PaletteRun { line });
                (self.repaint)();
            }
            Outcome::Fill(line) => self.input.set_value(&line),
            Outcome::Unavailable(line) => {
                self.render();
                util::set_attr(&self.ask, "data-class", "unavailable");
                let open = crate::i18n::t("palette.open_in_shell", &[]);
                util::set_text(&self.ask, &crate::i18n::t("palette.unavailable", &[("line", &line), ("open", &open)]));
                self.set_to_shell(true);
                *self.offered.borrow_mut() = Some(line);
                return;
            }
            Outcome::Ask | Outcome::Nothing => {}
        }
        self.render();
    }

    /// Draw the rows and the ask line from the state.
    fn render(&self) {
        let state = self.state.borrow();
        let Some(p) = state.as_ref() else { return };
        util::clear_children(&self.list);
        let rows = p.visible();
        if rows.is_empty() {
            let none = util::create_element_with_class("li", "cmd-palette-empty");
            util::set_text(&none, &crate::i18n::t("palette.no_match", &[]));
            util::append(&self.list, &none);
        }
        let mut chosen = None;
        for (i, e) in rows.iter().enumerate() {
            let row = util::create_element_with_class("li", "cmd-palette-row");
            util::set_attr(&row, "role", "option");
            util::set_attr(&row, "data-index", &i.to_string());
            util::set_attr(&row, "data-class", e.effect.label());
            let selected = i == p.selected();
            util::set_attr(&row, "aria-selected", if selected { "true" } else { "false" });
            let line = util::create_element_with_class("span", "cmd-palette-line");
            util::set_text(&line, &e.line);
            let about = util::create_element_with_class("span", "cmd-palette-about");
            util::set_text(&about, &e.summary);
            util::append(&row, &line);
            util::append(&row, &about);
            if let Some(h) = p.elsewhere(e) {
                util::set_attr(&row, "data-elsewhere", h);
                let mark = util::create_element_with_class("span", "cmd-palette-elsewhere");
                util::set_text(&mark, &crate::i18n::t("palette.elsewhere", &[("handler", h)]));
                util::append(&row, &mark);
            }
            util::append(&self.list, &row);
            if selected {
                chosen = Some(row);
            }
        }
        if let Some(row) = chosen {
            util::reveal(&row);
        }
        match p.confirming() {
            Some(e) => {
                let key = if e.effect == Effect::Destroy { "palette.ask_destroy" } else { "palette.ask_act" };
                util::set_attr(&self.ask, "data-class", e.effect.label());
                util::set_text(&self.ask, &crate::i18n::t(key, &[("line", &e.line)]));
            }
            None => util::set_text(&self.ask, ""),
        }
    }
}
