//! **The User Guide's DOM** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5). The pages are
//! `crate::shell::guide`'s data; this draws one of them.
//!
//! - **Every page opens on one row**: *Back* (up one level), the two top levels — Topics · FAQ & troubleshooting —
//!   and the search box.
//! - **Topics**, where the Guide opens (operator 12-21): a card per topic, its icon, title and one line, and the
//!   glossary as the last card.
//! - **A topic**: its intro; a card per guide (operator 12-22: the layer between a topic and its steps), or the only
//!   guide in place; then the windows it is about. **A guide**: how it works, in paragraphs; then a card per task
//!   with its steps, a step that can be done carrying an *Open …* button
//!   that runs the step's command through the palette's road (`Action::PaletteRun`) and shows the command itself,
//!   so the person learns what to type next time. ⛔ **The shell
//!   is opt-in** (operator 12-21): a guide with shell lines carries *Show shell commands*, and only then does a card
//!   show the same task in the shell, or a task only the shell does appear.
//! - **FAQ & troubleshooting**: *something's wrong* first, then common questions; an answer a window settles carries
//!   its *Open …* button.
//! - **Glossary**: a table, word and meaning, sorted in the person's language.
//! - **Search**: the results of the top row's box; a result leads to the topic, the glossary or FAQ.

use web_sys::Element;

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::icons::guide_icon;
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::guide::{self, Faq, Guide, Icon, Page, Step, Topic};
use crate::shell::views::guide::{BACK_EVENT, PAGE_EVENT, SEARCH_ENTER_EVENT, SEARCH_EVENT, SEARCH_FIELD, SHELL_EVENT};

fn t(key: &str) -> String {
    crate::i18n::t(key, &[])
}

pub fn render(container: &Element, ctx: &DomCtx, page: Page, query: &str, shell: bool) {
    util::clear_children(container);
    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::GUIDE_SURFACE);
    util::set_attr(&wrap, "data-view", "guide");
    util::set_attr(&wrap, "data-page", &page.key());
    util::append(&wrap, &top_row(ctx, page, query));
    match page {
        Page::Topics => topics(&wrap, ctx),
        Page::Topic(topic) => one_topic(&wrap, ctx, topic, shell),
        Page::Guide(topic, g) => one_guide(&wrap, ctx, topic, g, shell),
        Page::Glossary => glossary(&wrap),
        Page::Help => help(&wrap, ctx),
        Page::Search => search(&wrap, ctx, query, shell),
    }
    util::append(container, &wrap);
}

fn heading(text: &str) -> Element {
    let h = util::create_element("h2");
    util::set_attr(&h, "style", theme::PANEL_TITLE);
    util::set_text(&h, text);
    h
}

fn line(text: &str, style: &str) -> Element {
    let p = util::create_element("p");
    util::set_attr(&p, "style", style);
    util::set_text(&p, text);
    p
}

fn grid() -> Element {
    let g = util::create_element("div");
    util::set_attr(&g, "style", theme::GUIDE_GRID);
    g
}

fn topics(wrap: &Element, ctx: &DomCtx) {
    util::append(wrap, &heading(&crate::i18n::window_title(crate::shell::views::guide::TYPE_NAME)));
    util::append(wrap, &line(&t("guide.topics_lead"), theme::GUIDE_GREETING));
    let g = grid();
    for topic in guide::TOPICS {
        let card = components::card_button(ctx, guide_icon(topic.icon), &t(topic.title), &t(topic.intro), PAGE_EVENT, &Page::Topic(topic).key());
        util::set_attr(&card, "data-guide-topic", topic.id);
        util::append(&g, &card);
    }
    // The words, last: a place a person goes on purpose, never where the Guide drops them (operator 12-21).
    let words = components::card_button(ctx, guide_icon(Icon::Glossary), &t("guide.glossary"), &t("guide.way.glossary"), PAGE_EVENT, &Page::Glossary.key());
    util::set_attr(&words, "data-guide-way", &Page::Glossary.key());
    util::append(&g, &words);
    util::append(wrap, &g);
    util::append(wrap, &components::hint_line(&t("guide.commands_tip")));
}

/// One step: its sentence, and when it can be done, the *Open …* button and the command it runs.
fn step_row(ctx: &DomCtx, step: &Step) -> Element {
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::GUIDE_STEP);
    let text = util::create_element("span");
    util::set_text(&text, &step.sentence());
    util::append(&row, &text);
    if let Some(command) = step.does {
        let b = components::button_action(
            ctx,
            &guide::step_label(command),
            ButtonKind::Secondary,
            Action::PaletteRun { line: command.to_string() },
        );
        util::set_attr(&b, "data-guide-does", command);
        util::append(&row, &b);
        // The command itself, so the person can type it in the palette next time.
        let code = util::create_element("code");
        util::set_attr(&code, "style", theme::GUIDE_COMMAND);
        util::set_text(&code, command);
        util::append(&row, &code);
    }
    row
}

fn page_head(wrap: &Element, icon: Icon, title: &str, intro: &str) {
    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::GUIDE_TOPIC_HEAD);
    util::append(&head, &guide_icon(icon));
    util::append(&head, &heading(title));
    util::append(wrap, &head);
    util::append(wrap, &line(intro, theme::GUIDE_GREETING));
}

/// A topic: its intro, then its guides — a card each, or the only one in place ([`Topic::single`]) — then the
/// windows it is about.
fn one_topic(wrap: &Element, ctx: &DomCtx, topic: &'static Topic, shell: bool) {
    page_head(wrap, topic.icon, &t(topic.title), &t(topic.intro));
    match topic.single() {
        Some(only) => guide_body(wrap, ctx, only, shell),
        None => {
            let g = grid();
            for guide in topic.guides {
                let card = components::card_button(ctx, guide_icon(topic.icon), &t(guide.title), &t(guide.line), PAGE_EVENT, &Page::Guide(topic, guide).key());
                util::set_attr(&card, "data-guide-guide", guide.id);
                util::append(&g, &card);
            }
            util::append(wrap, &g);
        }
    }

    util::append(wrap, &components::subheading(&t("guide.windows")));
    let (table, body) = components::table(&[&t("guide.col.window"), &t("guide.col.about"), ""]);
    for name in topic.windows {
        let command = format!("open {name}"); // i18n-ignore — a command line, not copy
        let open = components::button_action(ctx, &guide::step_label(&command), ButtonKind::Small, Action::PaletteRun { line: command });
        let row = components::tr(vec![
            components::td_text(&crate::i18n::window_title(name)),
            components::td_text(&crate::i18n::window_description(name).unwrap_or_default()),
            components::td(&open),
        ]);
        util::set_attr(&row, "data-guide-window", name);
        util::append(&body, &row);
    }
    util::append(wrap, &table);
}

/// ⭐ **One guide, on its own page** (operator 12-22): the topic it is in, how it works, then what to do.
fn one_guide(wrap: &Element, ctx: &DomCtx, topic: &'static Topic, guide: &'static Guide, shell: bool) {
    // Where it is, as one line: the topic's title, which *Back* goes to.
    util::append(wrap, &components::hint_line(&t(topic.title)));
    page_head(wrap, topic.icon, &t(guide.title), &t(guide.line));
    guide_body(wrap, ctx, guide, shell);
}

/// A guide's paragraphs, the shell toggle where it has something to show, and its task cards.
fn guide_body(wrap: &Element, ctx: &DomCtx, guide: &'static Guide, shell: bool) {
    if !guide.body.is_empty() {
        let about = util::create_element("div");
        util::set_attr(&about, "style", theme::GUIDE_BODY);
        util::set_attr(&about, "data-guide-body", guide.id);
        for paragraph in guide.body {
            let p = line(&paragraph.sentence(), theme::GUIDE_GREETING);
            util::set_attr(&p, "data-guide-paragraph", paragraph.text);
            util::append(&about, &p);
        }
        util::append(wrap, &about);
    }
    // ⛔ Opt-in (operator 12-21: *"maybe like an advanced button that … expands it"*): offered only where there is
    // something to show, and remembered once chosen.
    if guide.has_shell() {
        let (label, to) = if shell { ("guide.shell.hide", "off") } else { ("guide.shell.show", "on") };
        let kind = if shell { ButtonKind::SmallCurrent } else { ButtonKind::Small };
        let toggle = components::button_value(ctx, &t(label), kind, SHELL_EVENT, to);
        util::set_attr(&toggle, "data-field", "guide-shell-toggle");
        util::set_attr(&toggle, "aria-pressed", if shell { "true" } else { "false" });
        util::append(wrap, &toggle);
    }

    for task in guide.tasks.iter().filter(|task| shell || !task.shell_only) {
        let card = components::card(&t(task.title));
        util::set_attr(&card, "data-guide-task", task.title);
        let steps = util::create_element("ol");
        util::set_attr(&steps, "style", theme::GUIDE_STEPS);
        for step in task.steps {
            let li = util::create_element("li");
            util::append(&li, &step_row(ctx, step));
            util::append(&steps, &li);
        }
        util::append(&card, &steps);
        if shell && (!task.shell.is_empty() || task.shell_note.is_some()) {
            util::append(&card, &in_the_shell(task));
        }
        util::append(wrap, &card);
    }
}

/// ⭐ **The same task in the shell** (operator 12-21): the lines a person types in the Shell window, one per row, as
/// code — shown, never run here (a line needs a Shell's peer and directory) — and what the shell cannot do for it.
fn in_the_shell(task: &guide::Task) -> Element {
    let block = util::create_element("div");
    util::set_attr(&block, "style", theme::GUIDE_SHELL);
    util::set_attr(&block, "data-guide-shell", task.title);
    let label = util::create_element("div");
    util::set_attr(&label, "style", theme::GUIDE_SHELL_LABEL);
    util::set_text(&label, &t("guide.in_the_shell"));
    util::append(&block, &label);
    for shell_line in task.shell {
        let code = util::create_element("code");
        util::set_attr(&code, "style", theme::GUIDE_SHELL_LINE);
        util::set_attr(&code, "data-guide-shell-line", shell_line);
        util::set_text(&code, shell_line);
        util::append(&block, &code);
    }
    if let Some(note) = task.shell_note {
        util::append(&block, &components::hint_line(&t(note)));
    }
    block
}

/// ⭐ **FAQ & troubleshooting** (operator 12-21): what is wrong first, then what people ask. Each entry a card:
/// the question as its title, the answer, and the window that settles it.
fn help(wrap: &Element, ctx: &DomCtx) {
    util::append(wrap, &heading(&t("guide.help")));
    util::append(wrap, &line(&t("guide.help.lead"), theme::GUIDE_GREETING));
    for (section, entries) in [("guide.help.problems", guide::PROBLEMS), ("guide.help.questions", guide::QUESTIONS)] {
        util::append(wrap, &components::subheading(&t(section)));
        for entry in entries {
            util::append(wrap, &faq_card(ctx, entry));
        }
    }
}

fn faq_card(ctx: &DomCtx, entry: &Faq) -> Element {
    let card = components::card(&t(entry.question));
    util::set_attr(&card, "data-guide-faq", entry.question);
    util::append(&card, &step_row(ctx, &entry.answer));
    card
}

fn glossary(wrap: &Element) {
    util::append(wrap, &heading(&t("guide.glossary")));
    let (table, body) = components::table(&[&t("guide.col.word"), &t("guide.col.means")]);
    for (word, means) in guide::glossary() {
        let row = components::tr(vec![components::td_text(&word), components::td_text(&means)]);
        util::set_attr(&row, "data-guide-term", &word);
        util::append(&body, &row);
    }
    util::append(wrap, &table);
}

/// ⭐ **Every page opens on one row** (operator 12-18: *"make search sit on the same row as the back button … so you
/// can jump right in or jump to a new top level"*): *Back* — up one level, idle on Topics (operator 12-21) — the two
/// top levels, Topics and FAQ & troubleshooting, with the one the person is in marked, and the search box taking the
/// rest. Typing in it from any page goes to the results
/// (`GuideWindow::handle_action`). The row has one shape on every page and the box a key, so the in-place redraw
/// keeps the same box, and the cursor in it, when the page under it turns into the results.
fn top_row(ctx: &DomCtx, page: Page, query: &str) -> Element {
    use wasm_bindgen::JsCast;
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::GUIDE_ROW);
    util::set_attr(&row, "data-field", "guide-row");
    // Up one level, or to the top level this page was opened from (`GuideWindow::handle_action`).
    let back = components::button_value(ctx, &t("btn.back"), ButtonKind::Small, BACK_EVENT, "");
    util::set_attr(&back, "data-field", "guide-back");
    if page == Page::Topics {
        util::set_attr(&back, "disabled", "");
    }
    util::append(&row, &back);
    for (label, to) in [("guide.topics", Page::Topics), ("guide.help", Page::Help)] {
        let here = page == to || (to == Page::Topics && matches!(page, Page::Topic(_) | Page::Guide(..) | Page::Glossary));
        let kind = if here { ButtonKind::SmallCurrent } else { ButtonKind::Small };
        let b = components::button_value(ctx, &t(label), kind, PAGE_EVENT, &to.key());
        util::set_attr(&b, "data-guide-level", &to.key());
        if here {
            util::set_attr(&b, "aria-current", "page");
        }
        util::append(&row, &b);
    }

    let placeholder = t("guide.search_placeholder");
    let input = components::text_input(ctx, SEARCH_FIELD, query, &placeholder);
    input.set_attribute("type", "search").ok();
    input.set_attribute("aria-label", &placeholder).ok();
    util::set_attr(&input, "data-key", SEARCH_FIELD);
    {
        let (actions, rp, window_id) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id);
        ctx.listen(&input, "input", move |ev| {
            let value = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            actions.push(Action::WindowEvent { window_id, event: SEARCH_EVENT.into(), value });
            rp();
        });
    }
    {
        // Enter: to the results, or on them, the first result (`SEARCH_ENTER_EVENT`).
        let (actions, rp, window_id) = (ctx.actions.clone(), ctx.repaint.clone(), ctx.window_id);
        ctx.listen(&input, "keydown", move |ev| {
            let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>() else { return };
            if key.key() != "Enter" || key.is_composing() {
                return;
            }
            ev.prevent_default();
            let value = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                .map(|i| i.value())
                .unwrap_or_default();
            actions.push(Action::WindowEvent { window_id, event: SEARCH_ENTER_EVENT.into(), value });
            rp();
        });
    }
    if page == Page::Search {
        util::set_attr(&input, "data-window-primary", "");
    }
    let place = util::create_element("div");
    util::set_attr(&place, "style", theme::GUIDE_ROW_SEARCH);
    util::append(&place, &input);
    util::append(&row, &place);
    row
}

/// The results of what is typed in the top row's box.
fn search(wrap: &Element, ctx: &DomCtx, query: &str, shell: bool) {
    util::append(wrap, &heading(&t("guide.search")));

    if query.trim().is_empty() {
        util::append(wrap, &components::hint_line(&t("guide.search_hint")));
        return;
    }
    let hits = guide::search(query, shell);
    if hits.is_empty() {
        util::append(wrap, &components::empty(&t("guide.search_none")));
        return;
    }
    let (table, body) = components::table(&[&t("guide.col.found"), &t("guide.col.about")]);
    for hit in hits {
        let go = components::button_value(ctx, &hit.title, ButtonKind::Plain, PAGE_EVENT, &hit.page.key());
        let row = components::tr(vec![components::td(&go), components::td_text(&hit.line)]);
        util::set_attr(&row, "data-guide-hit", &hit.page.key());
        util::append(&body, &row);
    }
    util::append(wrap, &table);
}
