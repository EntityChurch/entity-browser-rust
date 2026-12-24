//! **The User Guide's DOM** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5). The pages are
//! `crate::shell::guide`'s data; this draws one of them.
//!
//! - **Home**: a greeting and the three ways in — Topics · Glossary · Search — as big cards.
//! - **Topics**: a card per topic, its icon, title and one line.
//! - **A topic**: its intro; a card per task with its steps, a step that can be done carrying an *Open …* button
//!   that runs the step's command through the palette's road (`Action::PaletteRun`) and shows the command itself,
//!   so the person learns what to type next time; then the windows the topic is about, one line each.
//! - **Glossary**: a table, word and meaning, sorted in the person's language.
//! - **Search**: the results of the top row's box, which every page but home carries beside *Back* and the two top
//!   levels; a result leads to the topic or the glossary.

use web_sys::Element;

use crate::shell::action::Action;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::icons::guide_icon;
use crate::shell::dom::theme;
use crate::shell::dom::util;
use crate::shell::dom::DomCtx;
use crate::shell::guide::{self, Icon, Page, Topic};
use crate::shell::views::guide::{BACK_EVENT, PAGE_EVENT, SEARCH_ENTER_EVENT, SEARCH_EVENT, SEARCH_FIELD};

fn t(key: &str) -> String {
    crate::i18n::t(key, &[])
}

pub fn render(container: &Element, ctx: &DomCtx, page: Page, query: &str) {
    util::clear_children(container);
    let wrap = util::create_element("div");
    util::set_attr(&wrap, "style", theme::GUIDE_SURFACE);
    util::set_attr(&wrap, "data-view", "guide");
    util::set_attr(&wrap, "data-page", &page.key());
    if page != Page::Home {
        util::append(&wrap, &top_row(ctx, page, query));
    }
    match page {
        Page::Home => home(&wrap, ctx),
        Page::Topics => topics(&wrap, ctx),
        Page::Topic(topic) => one_topic(&wrap, ctx, topic),
        Page::Glossary => glossary(&wrap),
        Page::Search => search(&wrap, ctx, query),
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

fn home(wrap: &Element, ctx: &DomCtx) {
    util::append(wrap, &heading(&crate::i18n::window_title(crate::shell::views::guide::TYPE_NAME)));
    util::append(wrap, &line(&t("guide.greeting"), theme::GUIDE_GREETING));
    let g = grid();
    for (icon, title, about, page) in [
        (Icon::Topics, "guide.topics", "guide.way.topics", Page::Topics),
        (Icon::Glossary, "guide.glossary", "guide.way.glossary", Page::Glossary),
        (Icon::Search, "guide.search", "guide.way.search", Page::Search),
    ] {
        let card = components::card_button(ctx, guide_icon(icon), &t(title), &t(about), PAGE_EVENT, &page.key());
        util::set_attr(&card, "data-guide-way", &page.key());
        util::append(&g, &card);
    }
    util::append(wrap, &g);
    util::append(wrap, &components::hint_line(&t("guide.commands_tip")));
}

fn topics(wrap: &Element, ctx: &DomCtx) {
    util::append(wrap, &heading(&t("guide.topics")));
    let g = grid();
    for topic in guide::TOPICS {
        let card = components::card_button(ctx, guide_icon(topic.icon), &t(topic.title), &t(topic.intro), PAGE_EVENT, &Page::Topic(topic).key());
        util::set_attr(&card, "data-guide-topic", topic.id);
        util::append(&g, &card);
    }
    util::append(wrap, &g);
}

fn one_topic(wrap: &Element, ctx: &DomCtx, topic: &'static Topic) {
    let head = util::create_element("div");
    util::set_attr(&head, "style", theme::GUIDE_TOPIC_HEAD);
    util::append(&head, &guide_icon(topic.icon));
    util::append(&head, &heading(&t(topic.title)));
    util::append(wrap, &head);
    util::append(wrap, &line(&t(topic.intro), theme::GUIDE_GREETING));

    for task in topic.tasks {
        let card = components::card(&t(task.title));
        util::set_attr(&card, "data-guide-task", task.title);
        let steps = util::create_element("ol");
        util::set_attr(&steps, "style", theme::GUIDE_STEPS);
        for step in task.steps {
            let li = util::create_element("li");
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
            util::append(&li, &row);
            util::append(&steps, &li);
        }
        util::append(&card, &steps);
        util::append(wrap, &card);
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

/// ⭐ **Every page but home opens on one row** (operator 12-18: *"make search sit on the same row as the back button
/// … so you can jump right in or jump to a new top level"*): *Back*, the two top levels — Topics, Glossary — with the
/// one the person is in marked, and the search box taking the rest. Typing in it from any page goes to the results
/// (`GuideWindow::handle_action`). The row has one shape on every page and the box a key, so the in-place redraw
/// keeps the same box, and the cursor in it, when the page under it turns into the results.
fn top_row(ctx: &DomCtx, page: Page, query: &str) -> Element {
    use wasm_bindgen::JsCast;
    let row = util::create_element("div");
    util::set_attr(&row, "style", theme::GUIDE_ROW);
    util::set_attr(&row, "data-field", "guide-row");
    // Where the person came from (`GuideWindow`'s history), or up when there is none.
    let back = components::button_value(ctx, &t("btn.back"), ButtonKind::Small, BACK_EVENT, "");
    util::set_attr(&back, "data-field", "guide-back");
    util::append(&row, &back);
    for (label, to) in [("guide.topics", Page::Topics), ("guide.glossary", Page::Glossary)] {
        let here = page == to || (to == Page::Topics && matches!(page, Page::Topic(_)));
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
        // Arrived from home's Search card: the cursor goes to the box.
        util::focus_once_per_window(&input);
        util::set_attr(&input, "data-window-primary", "");
    }
    let place = util::create_element("div");
    util::set_attr(&place, "style", theme::GUIDE_ROW_SEARCH);
    util::append(&place, &input);
    util::append(&row, &place);
    row
}

/// The results of what is typed in the top row's box.
fn search(wrap: &Element, ctx: &DomCtx, query: &str) {
    util::append(wrap, &heading(&t("guide.search")));

    if query.trim().is_empty() {
        util::append(wrap, &components::hint_line(&t("guide.search_hint")));
        return;
    }
    let hits = guide::search(query);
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
