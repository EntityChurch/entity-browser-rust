//! The Builds window's drawing (`crate::shell::views::builds`): one bar (whose builds · Refresh) above
//! three bounded groups (S2), **what is being watched first** (operator 12-16 (i): the log sat under
//! a runner card, a table of ids and every output): the run open — what it printed, in a box of its
//! own height pinned to the newest line, then what it was built from, the files each output holds
//! (each one shown or saved on asking), then under *Details* every hash and setting it ran under and
//! the records about each output, grouped by key; every run as a table (S7), each named by its
//! repository and step; and last the runner the host offers.
//!
//! ⛔ **Judges nothing** (PACKAGE A5-1): every setting is printed as the record states it, *not
//! stated* where it states none (A6-3), and no word here says *trusted* or *verified*.

use entity_hash::Hash;
use entity_local_files::BundleEntry;
use entity_sdk_repos::build::BuiltFrom;
use entity_sdk_repos::commit::CommitRead;
use entity_sdk_workload::records::{Isolation, Offered, Run};
use entity_sdk_workload::review::{Reading, Settings, UnderKey};
use web_sys::Element;

use crate::i18n::t;
use crate::shell::dom::components::{self, ButtonKind};
use crate::shell::dom::{theme, util, DomCtx};
use crate::shell::views::builds::{
    file_value, going, step_of, Files, Load, OpenRun, Records, State, Text, DETAILS_EVENT, HOST_EVENT, LOOK_AT, REFRESH_EVENT,
    RUN_EVENT, SAVE_FILE_EVENT, SHOW_FILE_EVENT, MORE_FILES_EVENT,
};
use crate::shell::views::repos::Whose;

/// The first 12 characters of a hash, as every window shortens one.
fn short(h: &Hash) -> String {
    h.to_hex().chars().take(12).collect()
}

pub fn render(container: &Element, ctx: &DomCtx, state: &State, hosts: &[(String, Whose)], name: &dyn Fn(&str) -> String) {
    util::clear_children(container);
    let body = util::create_element("div");
    util::set_attr(&body, "style", theme::BUILDS_BODY);
    util::set_attr(&body, "data-field", "builds");
    let bar = util::create_element_with_class("div", "fm-toolbar");
    util::append(&bar, &host_pick(ctx, state, hosts, name));
    util::append(&bar, &util::create_element_with_class("span", "fm-spacer"));
    util::append(&bar, &components::button(ctx, &t("btn.refresh", &[]), ButtonKind::Secondary, REFRESH_EVENT));
    util::append(&body, &bar);
    let host = name(&state.host);
    // Read from the host's publication (BLD-3): what that is, said once, above what it shows.
    if let Some(origin) = &state.origin {
        let line = components::hint_line(&t("builds.from_publication", &[("host", &host), ("origin", origin)]));
        util::set_attr(&line, "data-field", "builds-published");
        util::append(&body, &line);
    }
    // A link pointed at a run this host's list does not hold.
    if state.aim_missed {
        let line = components::notice(&t("builds.aimed_missing", &[("host", &host)]));
        util::set_attr(&line, "data-field", "builds-aimed-missing");
        util::append(&body, &line);
    }
    // A walking build's next step before its run exists: its image may be built first (`B-406`).
    if let Some(step) = crate::shell::views::builds::preparing(state) {
        let line = components::hint_line(&t("builds.preparing", &[("host", &host), ("step", &step)]));
        util::set_attr(&line, "data-field", "builds-preparing");
        util::append(&body, &line);
    }
    if let Some(open) = &state.open {
        util::append(&body, &opened(ctx, state, open, &host));
    }
    util::append(&body, &runs(ctx, state, &host));
    // A publication carries no runner (RUNNER 15.2 is the host's, live).
    if state.origin.is_none() {
        util::append(&body, &runner(&state.runner, &host));
    }
    util::append(container, &body);
}

/// Whose builds: this device, the native peers it manages, the peers it is connected to.
fn host_pick(ctx: &DomCtx, state: &State, hosts: &[(String, Whose)], name: &dyn Fn(&str) -> String) -> Element {
    let labels: Vec<(String, String)> = hosts
        .iter()
        .map(|(pid, w)| {
            let label = match w {
                Whose::ThisDevice => t("sysoverview.card_device", &[]),
                _ => name(pid),
            };
            (pid.clone(), label)
        })
        .collect();
    let options: Vec<(&str, &str)> = labels.iter().map(|(p, l)| (p.as_str(), l.as_str())).collect();
    let pick = components::select_toolbar(ctx, &options, &state.host, HOST_EVENT);
    util::set_attr(&pick, "aria-label", &t("builds.host", &[]));
    util::set_attr(&pick, "data-field", "builds-host");
    pick
}

/// The runner the host offers for containers, or that it offers none (RUNNER 15.2).
fn runner(read: &Load<Option<Offered>>, host: &str) -> Element {
    let card = components::card(&t("builds.runner", &[]));
    util::set_attr(&card, "data-field", "builds-runner");
    let line = match read {
        Load::Loading => components::loading(&t("status.loading", &[])),
        Load::Refused => components::error(&t("builds.refused", &[("host", host)])),
        Load::Failed(why) => components::error(&t("builds.unreadable", &[("host", host), ("why", why)])),
        Load::Ready(None) => components::empty(&t("builds.runner_none", &[("host", host)])),
        Load::Ready(Some(o)) => {
            let text = match &o.shown_by {
                Some(run) => t("builds.runner_shown", &[("runner", &short(&o.runner)), ("run", &short(run))]),
                None => t("builds.runner_offered", &[("runner", &short(&o.runner))]),
            };
            components::hint_line(&text)
        }
    };
    util::append(&card, &line);
    card
}

/// Every run, failed ones too (A4-1), newest first, each with the settings it ran under.
fn runs(ctx: &DomCtx, state: &State, host: &str) -> Element {
    let card = components::card(&t("builds.runs", &[]));
    util::set_attr(&card, "data-field", "builds-runs");
    let rows = match &state.runs {
        Load::Loading => return with(card, components::loading(&t("status.loading", &[]))),
        Load::Refused => return with(card, components::error(&t("builds.refused", &[("host", host)]))),
        Load::Failed(why) => {
            return with(card, components::error(&t("builds.unreadable", &[("host", host), ("why", why)])))
        }
        Load::Ready(rows) if rows.is_empty() && !state.partial => {
            let none = if state.origin.is_some() { "builds.no_published_runs" } else { "builds.no_runs" };
            return with(card, components::empty(&t(none, &[("host", host)])));
        }
        Load::Ready(rows) => rows,
    };
    // A walk of the publication that stopped short: the list is not all there is (`AP83`).
    if state.partial {
        let line = components::notice(&t("builds.partial", &[("host", host)]));
        util::set_attr(&line, "data-field", "builds-partial");
        util::append(&card, &line);
    }
    let (table, tbody) = components::table(&[
        &t("builds.col_instance", &[]),
        &t("builds.started", &[]),
        &t("builds.col_state", &[]),
        "",
    ]);
    util::set_attr(&table, "data-field", "builds-run-table");
    let open_at = state.open.as_ref().map(|o| o.at.as_str());
    // ⭐ A page at a time: a host keeps every run, so this list only grows (12-21).
    let (drawn, left) = state.pages.page(crate::shell::views::builds::RUNS_LIST, rows.len());
    for r in rows.iter().take(drawn) {
        let is_open = open_at == Some(r.at.as_str());
        let (label, value) = if is_open { (t("btn.close", &[]), "") } else { (t("builds.show", &[]), r.at.as_str()) };
        let row = components::tr(vec![
            components::td_text(&job(&r.instance, &state.repos)),
            components::td_text(&util::local_datetime(r.run.started_at)),
            components::td_text(&ended(&r.run)),
            components::td(&components::button_value(ctx, &label, ButtonKind::Small, RUN_EVENT, value)),
        ]);
        util::set_attr(&row, "data-key", &format!("run|{}", r.at));
        util::set_attr(&row, "data-field", "builds-run-row");
        util::append(&tbody, &row);
    }
    util::append(&card, &table);
    if let Some(more) = components::more(ctx, left, crate::shell::views::builds::MORE_RUNS_EVENT, "") {
        util::set_attr(&more, "data-field", "builds-runs-more");
        util::append(&card, &more);
    }
    card
}

/// A line of text, for a table cell that may instead hold a loading or error state.
fn span(text: &str) -> Element {
    let el = util::create_element("span");
    util::set_text(&el, text);
    el
}

fn with(card: Element, child: Element) -> Element {
    util::append(&card, &child);
    card
}

/// The run's program ended on its own (WORKLOAD's `ended_by: "payload"`), or no record says otherwise.
fn by_itself(r: &Run) -> bool {
    r.ended_by.as_deref().is_none_or(|by| by == "payload")
}

/// What a run is a run of: its repository and step (`views::builds::step_of`), else its instance.
fn job(instance: &str, repos: &[(String, String)]) -> String {
    match step_of(instance, repos) {
        Some((repo, Some(step))) => t("builds.step", &[("repo", repo), ("step", &step)]),
        Some((repo, None)) => repo.to_string(),
        None => instance.to_string(),
    }
}

/// A run's state in words, and how it ended when it has: *Succeeded* only for an exit of 0 with
/// nothing else to say; the record's own word for a state this window does not know.
fn ended(r: &Run) -> String {
    let word = match r.state.as_str() {
        "starting" => t("builds.state_starting", &[]),
        "running" => t("builds.state_running", &[]),
        "failed-to-start" => t("builds.state_not_started", &[]),
        "ended" if r.exit_code == Some(0) && by_itself(r) => t("builds.state_succeeded", &[]),
        "ended" => t("builds.state_failed", &[]),
        other => other.to_string(),
    };
    let mut parts = vec![word];
    if let Some(code) = r.exit_code.filter(|c| *c != 0) {
        parts.push(t("builds.exit", &[("code", &code.to_string())]));
    }
    // `payload`: the program ended by itself, the usual end, and nothing to say (12-16 (j): B's own
    // probe read *"Failed · ended by payload"*). Anything else stopped it, and says what.
    if let Some(by) = r.ended_by.as_deref().filter(|_| !by_itself(r)) {
        parts.push(t("builds.ended_by", &[("by", by)]));
    }
    if let Some(why) = &r.reason {
        parts.push(why.clone());
    }
    parts.join(" · ") // i18n-ignore — a separator between localized phrases
}

fn yes_no(b: bool) -> String {
    t(if b { "builds.yes" } else { "builds.no" }, &[])
}

fn stated(b: Option<bool>) -> String {
    b.map(yes_no).unwrap_or_else(|| t("builds.not_stated", &[]))
}

fn isolation(i: Option<&Isolation>) -> String {
    match i {
        Some(i) => t(
            "builds.isolation",
            &[("network", &yes_no(i.network)), ("files", &yes_no(i.files)), ("privilege", &yes_no(i.privilege))],
        ),
        None => t("builds.not_stated", &[]),
    }
}

/// PACKAGE A5-1's settings, as one line; `None` is *not stated* (A6-3).
fn settings_line(sandbox: Option<bool>, hermetic: Option<bool>, iso: Option<&Isolation>, instance: Option<&str>) -> String {
    t(
        "builds.settings",
        &[
            ("sandbox", &stated(sandbox)),
            ("hermetic", &stated(hermetic)),
            ("isolation", &isolation(iso)),
            ("instance", &instance.map(str::to_string).unwrap_or_else(|| t("builds.not_stated", &[]))),
        ],
    )
}

fn settings_of_run(r: &Run) -> String {
    settings_line(Some(r.sandbox), Some(r.hermetic), Some(&r.isolation), Some(&r.instance))
}

/// The runner chain (RUNNER §4): each key with its hash, short.
fn runner_chain(runner: &std::collections::BTreeMap<String, Hash>) -> String {
    if runner.is_empty() {
        return t("builds.not_stated", &[]);
    }
    runner.iter().map(|(k, h)| format!("{k} {}", short(h))).collect::<Vec<_>>().join(" · ") // i18n-ignore — keys and hashes
}

/// The run open: how it ended and when, what each input was and the files each output holds; then,
/// under *Details*, every hash and setting it ran under and the records about each output.
/// `host` is the host as this window names it, never its id (12-17 (e): a save line said a 46-character id).
fn opened(ctx: &DomCtx, state: &State, open: &OpenRun, host: &str) -> Element {
    let Some((_, row)) = state.open_row() else {
        let card = components::card(&t("builds.run", &[]));
        util::set_attr(&card, "data-field", "builds-open");
        let what = match &state.runs {
            Load::Ready(_) => components::empty(&t("builds.run_gone", &[])),
            _ => components::loading(&t("status.loading", &[])),
        };
        util::append(&card, &what);
        return card;
    };
    let card = components::card(&t("builds.run_named", &[("run", &row.run.id), ("instance", &job(&row.instance, &state.repos))]));
    util::set_attr(&card, "data-field", "builds-open");
    util::set_attr(&card, "data-key", &format!("open|{}", open.at));
    let r = &row.run;
    if state.follow && going(r) {
        util::append(&card, &components::hint_line(&t("builds.following", &[])));
    }

    let (table, tbody) = components::table(&["", ""]);
    let fact = |k: &str, v: Element| util::append(&tbody, &components::tr(vec![components::td_text(k), components::td(&v)]));
    fact(&t("builds.col_state", &[]), span(&ended(r)));
    fact(&t("builds.started", &[]), span(&util::local_datetime(r.started_at)));
    util::append(&card, &table);

    // What the run printed comes first: it is what a person opened a run going to watch.
    util::append(&card, &components::subheading(&t("builds.log", &[])));
    let log = match (&open.log, r.log.is_some(), r.state == "ended") {
        (_, _, false) if going(r) => live_log(open, host),
        (_, _, false) => components::hint_line(&t("builds.log_waiting", &[])),
        (_, false, true) => components::hint_line(&t("builds.log_none", &[])),
        (None, true, true) | (Some(Load::Loading), _, _) => components::loading(&t("status.loading", &[])),
        (Some(read), _, _) => {
            let b = text_box(read, host, &t("builds.log_empty", &[]));
            if matches!(read, Load::Ready(Text::Text(_))) {
                follow_bottom(&b, open.opening, false);
            }
            b
        }
    };
    util::set_attr(&log, "data-field", "builds-log");
    util::append(&card, &log);

    let (table, tbody) = components::table(&["", ""]);
    let fact = |k: &str, v: Element| util::append(&tbody, &components::tr(vec![components::td_text(k), components::td(&v)]));
    // A publication names each input by its hash (under Details); where it came from is read live.
    if state.origin.is_some() && !r.inputs.is_empty() {
        let line = components::hint_line(&t("builds.inputs_published", &[("host", host)]));
        util::set_attr(&line, "data-field", "builds-origin");
        fact(&t("builds.built_from", &[]), line);
    }
    for (n, h) in r.inputs.iter().filter(|_| state.origin.is_none()) {
        let read = match &open.origins {
            Load::Ready(by) => by.get(n).cloned().map(Load::Ready).unwrap_or(Load::Loading),
            Load::Loading => Load::Loading,
            Load::Refused => Load::Refused,
            Load::Failed(why) => Load::Failed(why.clone()),
        };
        let line = origin(&read, n, h, host);
        util::set_attr(&line, "data-field", "builds-origin");
        fact(&t("builds.built_from", &[]), line);
    }
    util::append(&card, &table);

    // A run going has kept no outputs yet; *left no outputs* is said of one that has ended.
    if r.outputs.is_empty() && !going(r) {
        util::append(&card, &components::hint_line(&t("builds.no_outputs", &[])));
    }
    for (n, h) in &r.outputs {
        util::append(&card, &components::subheading(&t("builds.output", &[("name", n), ("output", &short(h))])));
        let read = open.files.get(n).cloned().unwrap_or(Load::Loading);
        // A publication carries an output another step took by its hash only (meta `-22-u`).
        let intermediate = match &state.runs {
            Load::Ready(rows) => crate::shell::views::builds::taken_by_another(rows, h),
            _ => false,
        };
        files(ctx, &card, open, &read, n, host, intermediate);
    }

    // Model-held (`State::details_open`), so it holds under a teardown (`?morph=0`) too. The window
    // redraws in place since `B-381`; before that a `<details>` here re-rendered closed on every answer.
    let toggle = components::collapsible_header(ctx, &t("builds.details", &[]), state.details_open, DETAILS_EVENT);
    util::set_attr(&toggle, "data-field", "builds-details");
    util::append(&card, &toggle);
    if !state.details_open {
        return card;
    }
    let inside = util::create_element("div");
    util::set_attr(&inside, "data-field", "builds-details-body");
    let facts: Vec<(String, String)> = vec![
        (t("builds.col_settings", &[]), settings_of_run(r)),
        (t("builds.system", &[]), r.system.clone()),
        (t("builds.runner", &[]), runner_chain(&r.runner)),
        (t("builds.description", &[]), r.description.to_hex()),
        (t("builds.attempt", &[]), r.attempt.to_string()),
    ];
    let (table, tbody) = components::table(&["", ""]);
    for (k, v) in facts {
        util::append(&tbody, &components::tr(vec![components::td_text(&k), components::td_mono(&v)]));
    }
    for (n, h) in &r.inputs {
        let k = t("builds.input", &[("name", n)]);
        util::append(&tbody, &components::tr(vec![components::td_text(&k), components::td_mono(&h.to_hex())]));
    }
    if let Some(log) = &r.log {
        util::append(&tbody, &components::tr(vec![components::td_text(&t("builds.log", &[])), components::td_mono(&log.to_hex())]));
    }
    util::append(&inside, &table);
    for (n, h) in &r.outputs {
        util::append(&inside, &components::subheading(&t("builds.output", &[("name", n), ("output", &short(h))])));
        let read = open.records.get(n).cloned().unwrap_or(Load::Loading);
        records(&inside, &read, host);
    }
    util::append(&card, &inside);
    card
}

/// What one input was: the repository version, with what its commit says, another step's output and
/// the run that made it, or that it is not known.
fn origin(read: &Load<BuiltFrom>, name: &str, input: &Hash, host: &str) -> Element {
    match read {
        Load::Loading => components::loading(&t("status.loading", &[])),
        Load::Refused => components::error(&t("builds.refused", &[("host", host)])),
        Load::Failed(why) => components::error(&t("builds.unreadable", &[("host", host), ("why", why)])),
        Load::Ready(BuiltFrom::NotARepository) => {
            span(&t("builds.from_not_repo", &[("name", name), ("input", &short(input))]))
        }
        Load::Ready(BuiltFrom::NotFound { repo }) => span(&t(
            "builds.from_not_found",
            &[("repo", repo.as_str()), ("n", &LOOK_AT.to_string()), ("input", &short(input))],
        )),
        Load::Ready(BuiltFrom::StepOutput { step, run_path: Some(at) }) => {
            let run = at.rsplit('/').next().unwrap_or(at);
            span(&t("builds.from_step", &[("step", step), ("run", run)]))
        }
        Load::Ready(BuiltFrom::StepOutput { step, run_path: None }) => {
            span(&t("builds.from_step_unknown", &[("step", step), ("input", &short(input))]))
        }
        Load::Ready(BuiltFrom::Version { repo, entry }) => {
            let repo = repo.as_str();
            let version = short(&entry.version);
            let message = match &entry.commit {
                Some(CommitRead::Attributed(c)) | Some(CommitRead::Unattributed(c, _)) => c.message.clone(),
                _ => None,
            };
            let text = match message.filter(|m| !m.is_empty()) {
                Some(m) => t("builds.from_version_said", &[("repo", repo), ("version", &version), ("message", &m)]),
                None => t("builds.from_version", &[("repo", repo), ("version", &version)]),
            };
            span(&text)
        }
    }
}

/// What a run still going has printed so far, pinned to its newest line, with what is not shown said.
fn live_log(open: &OpenRun, host: &str) -> Element {
    match &open.live {
        None | Some(Load::Loading) => components::loading(&t("status.loading", &[])),
        Some(Load::Refused) => components::error(&t("builds.refused", &[("host", host)])),
        Some(Load::Failed(why)) => components::error(&t("builds.unreadable", &[("host", host), ("why", why)])),
        // No live log there yet: it is asked again every second while the run is going.
        Some(Load::Ready(None)) => components::hint_line(&t("builds.log_live_none", &[])),
        Some(Load::Ready(Some(live))) => {
            let wrap = util::create_element("div");
            util::append(&wrap, &components::hint_line(&t("builds.log_live", &[])));
            if live.missed {
                util::append(&wrap, &components::notice(&t("builds.log_live_missed", &[])));
            }
            if live.bytes.is_empty() {
                util::append(&wrap, &components::hint_line(&t("builds.log_live_empty", &[])));
            } else {
                let pre = util::create_element("pre");
                util::set_attr(&pre, "style", theme::BUILD_LOG);
                util::set_attr(&pre, "data-field", "builds-live-log");
                util::set_text(&pre, &String::from_utf8_lossy(&live.bytes));
                util::append(&wrap, &pre);
                follow_bottom(&pre, open.opening, true);
            }
            wrap
        }
    }
}

thread_local! {
    /// Which log was drawn last (the opening, and whether live) and its height then, so a person who
    /// scrolled up is left there.
    static LOG_DRAWN: std::cell::Cell<(u64, bool, i32)> = const { std::cell::Cell::new((0, false, 0)) };
}

/// **A log opens at its end, and stays on its newest line while the person is there** — after the
/// redraw: a log drawn for the first time (another run, or the whole log once the run has ended) goes
/// to its last line (12-16 (j): an ended build opened at its first line, its error at the bottom);
/// one drawn again follows only when the box was at the end of what it held before.
fn follow_bottom(pre: &Element, opening: u64, live_log: bool) {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;
    let pre = pre.clone();
    let cb = Closure::once_into_js(move || {
        let Ok(live) = crate::shell::dom::morph::live(&pre).dyn_into::<web_sys::HtmlElement>() else { return };
        let (o, l, before) = LOG_DRAWN.with(|h| h.get());
        let first = (o, l) != (opening, live_log);
        if first || live.scroll_top() + live.client_height() >= before - 24 {
            live.set_scroll_top(live.scroll_height());
        }
        LOG_DRAWN.with(|h| h.set((opening, live_log, live.scroll_height())));
    });
    if let Some(win) = web_sys::window() {
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 0);
    }
}

/// Bytes read through the run, as a person reads them: text in a bounded box, or how many there are.
fn text_box(read: &Load<Text>, host: &str, empty: &str) -> Element {
    match read {
        Load::Loading => components::loading(&t("status.loading", &[])),
        Load::Refused => components::error(&t("builds.refused", &[("host", host)])),
        Load::Failed(why) => components::error(&t("builds.unreadable", &[("host", host), ("why", why)])),
        Load::Ready(Text::NotText(n)) => components::hint_line(&t("builds.not_text", &[("bytes", &n.to_string())])),
        Load::Ready(Text::Text(s)) if s.is_empty() => components::hint_line(empty),
        Load::Ready(Text::Text(s)) => {
            let pre = util::create_element("pre");
            util::set_attr(&pre, "style", theme::BUILD_LOG);
            util::set_text(&pre, s);
            pre
        }
    }
}

/// The files one output holds, as a table: each path, what it is, and for a file *Show* and *Save*
/// (S7). The whole output when it is one file or link. The file shown is drawn under the table.
fn files(ctx: &DomCtx, card: &Element, open: &OpenRun, read: &Load<Files>, output: &str, host: &str, intermediate: bool) {
    let entries = match read {
        Load::Loading => return util::append(card, &components::loading(&t("status.loading", &[]))),
        Load::Refused => return util::append(card, &components::error(&t("builds.refused", &[("host", host)]))),
        Load::Failed(why) => {
            return util::append(card, &components::error(&t("builds.unreadable", &[("host", host), ("why", why)])))
        }
        Load::Ready(None) if intermediate => {
            return util::append(card, &components::empty(&t("builds.files_digest_only", &[("host", host)])))
        }
        Load::Ready(None) => return util::append(card, &components::empty(&t("builds.files_none", &[("host", host)]))),
        Load::Ready(Some(e)) if e.is_empty() => return util::append(card, &components::empty(&t("builds.files_empty", &[]))),
        Load::Ready(Some(e)) => e,
    };
    let (table, tbody) = components::table(&[&t("builds.col_path", &[]), &t("builds.col_kind", &[]), ""]);
    util::set_attr(&table, "data-field", "builds-files");
    let shown = open.shown.as_ref().filter(|f| f.output == output);
    let saving = open.saving.as_ref().filter(|(o, _)| o == output).map(|(_, r)| r);
    let failed = open.save_failed.as_ref().filter(|(o, ..)| o == output).map(|(_, r, why)| (r, why));
    // ⭐ A page at a time (`B-413`): hundreds of rows, two buttons each, drawn on every render.
    let (drawn, left) = open.pages.page(output, entries.len());
    for (rel, entry) in entries.iter().take(drawn) {
        let path = if rel.is_empty() { output } else { rel.as_str() };
        let kind = match entry {
            BundleEntry::File { executable: true, .. } => t("builds.kind_program", &[]),
            BundleEntry::File { .. } => t("builds.kind_file", &[]),
            BundleEntry::Link { target } => t("builds.kind_link", &[("target", &String::from_utf8_lossy(target))]),
            BundleEntry::Directory => t("builds.kind_folder", &[]),
        };
        let acts = util::create_element("span");
        if let BundleEntry::File { executable, .. } = entry {
            let value = file_value(output, rel);
            // *Show* reads a file to print it here: a program is not text, and reading one whole
            // (123 MB, 12-17) to say *N bytes, not text* cost as much as saving it.
            if !executable {
                let is_shown = shown.is_some_and(|f| &f.rel == rel);
                let label = if is_shown { t("btn.close", &[]) } else { t("builds.show", &[]) };
                util::append(&acts, &components::button_value(ctx, &label, ButtonKind::Small, SHOW_FILE_EVENT, &value));
            }
            util::append(&acts, &components::button_value(ctx, &t("btn.save", &[]), ButtonKind::Small, SAVE_FILE_EVENT, &value));
        }
        let row = components::tr(vec![components::td_mono(path), components::td_text(&kind), components::td(&acts)]);
        util::set_attr(&row, "data-key", &format!("file|{rel}"));
        util::append(&tbody, &row);
        // ⭐ S10 (`B-414`): what this row's Show and Save answer, under this row — never under the
        // whole list, hundreds of rows from the button.
        let shown_here = shown.filter(|f| &f.rel == rel);
        let saving_here = saving.is_some_and(|r| r == rel);
        let failed_here = failed.filter(|(r, _)| *r == rel);
        if shown_here.is_some() || saving_here || failed_here.is_some() {
            let (panel_row, panel) = components::row_panel(3, "");
            util::set_attr(&panel_row, "data-key", &format!("file-panel|{rel}"));
            components::mark_row_open(&row);
            if saving_here {
                let line = components::loading(&t("builds.saving", &[("path", path), ("host", host)]));
                util::set_attr(&line, "data-field", "builds-saving");
                util::append(&panel, &line);
            }
            if let Some((_, why)) = failed_here {
                util::append(&panel, &components::error(&t("builds.save_failed", &[("why", why)])));
            }
            if let Some(f) = shown_here {
                let text = text_box(&f.text, host, &t("builds.files_empty", &[]));
                util::set_attr(&text, "data-field", "builds-file-text");
                util::append(&panel, &text);
            }
            util::append(&tbody, &panel_row);
        }
    }
    util::append(card, &table);
    if let Some(more) = components::more(ctx, left, MORE_FILES_EVENT, output) {
        util::set_attr(&more, "data-field", "builds-files-more");
        util::append(card, &more);
    }
}

/// The records about one output, by key (§2.5): each key's outputs, with the records naming each and
/// the settings every one of them was made under (A4-3).
fn records(card: &Element, read: &Load<Records>, host: &str) {
    let recs = match read {
        Load::Loading => return util::append(card, &components::loading(&t("status.loading", &[]))),
        Load::Refused => return util::append(card, &components::error(&t("builds.records_refused", &[]))),
        Load::Failed(why) => {
            return util::append(card, &components::error(&t("builds.unreadable", &[("host", host), ("why", why)])))
        }
        Load::Ready(r) => r,
    };
    for (at, why) in &recs.unreadable {
        util::append(card, &components::error(&t("builds.record_unreadable", &[("at", at), ("why", why)])));
    }
    if recs.keys.is_empty() && recs.unreadable.is_empty() {
        return util::append(card, &components::empty(&t("builds.no_records", &[])));
    }
    for under in &recs.keys {
        key_group(card, under);
    }
}

fn key_group(card: &Element, under: &UnderKey) {
    let k = &under.key;
    let key = t(
        "builds.key",
        &[
            ("format", &k.format),
            ("request", &short(&k.request)),
            ("target", if k.target.is_empty() { "—" } else { &k.target }), // i18n-ignore — an empty value
            ("inputs", &k.inputs.len().to_string()),
        ],
    );
    let line = components::hint_line(&key);
    util::set_attr(&line, "data-field", "builds-key");
    util::append(card, &line);
    if under.reading() == Reading::SeveralOutputs {
        let n = under.outputs.len().to_string();
        let note = components::notice(&t("builds.several_outputs", &[("n", &n)]));
        util::set_attr(&note, "data-field", "builds-several");
        util::append(card, &note);
    }
    for (attested, records) in &under.outputs {
        let summary = t(
            "builds.output_records",
            &[
                ("output", &short(attested)),
                ("records", &records.len().to_string()),
                ("parties", &under.parties(attested).len().to_string()),
            ],
        );
        util::append(card, &components::hint_line(&summary));
        let (table, tbody) = components::table(&[
            &t("builds.col_by", &[]),
            &t("builds.system", &[]),
            &t("builds.col_settings", &[]),
            &t("builds.runner", &[]),
        ]);
        util::set_attr(&table, "data-field", "builds-records");
        for p in records {
            let s: &Settings = &p.settings;
            let row = components::tr(vec![
                components::td_mono(&short(&p.attesting)),
                components::td_text(s.system.as_deref().unwrap_or(&t("builds.not_stated", &[]))),
                components::td_text(&settings_line(s.sandbox, s.hermetic, s.isolation.as_ref(), s.instance.as_deref())),
                components::td_mono(&runner_chain(&s.runner)),
            ]);
            util::set_attr(&row, "data-key", &format!("rec|{}", p.record.to_hex()));
            util::append(&tbody, &row);
        }
        util::append(card, &table);
    }
}
