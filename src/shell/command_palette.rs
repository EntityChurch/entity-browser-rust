//! **The command palette** — a face over the one command registry (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES`
//! §4b, `B-390`). Pure and native: what the palette offers, how a query narrows it, and what Enter does. The DOM
//! half is `crate::shell::dom::command_palette`; running a line is the app's (`Action::PaletteRun`), through a
//! `ShellModel` of its own, so a palette line is the same verb, the same op, as a Shell line (§2a §3.6).
//!
//! ⛔ **Nothing here lists a command.** Entries are derived from [`entity_shell::Registry`]; a parameter whose values
//! the host can enumerate (a window from the catalog, a fixed choice) expands into one entry per value.
//!
//! ⛔ **The effect class is consent, never authority** (§2a, arch's ruling): it decides whether Enter runs at once
//! or asks once. Whatever runs still dispatches under the window's grant.

use entity_shell::{Command, Effect, Kind, Needs, Registry};

/// One thing the palette offers: a whole line, or the start of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The shell line it runs (or, when not [`complete`](Self::complete), the line it starts).
    pub line: String,
    /// The one line shown beside it: the record's summary, or a window's description.
    pub summary: String,
    /// The class consent is asked by.
    pub effect: Effect,
    /// Every required parameter is given: Enter may run it.
    pub complete: bool,
    /// The handler it needs on the peer it addresses (`Needs::Handler`), if any: what [`Palette::elsewhere`]
    /// reads against the palette's own peer.
    pub handler: Option<&'static str>,
}

/// Can the palette supply what a command needs? It is bound to a peer and can open windows and manage peers; it
/// has **no scrollback and no tail list of its own**, so a command that needs either is not offered here (§4: a
/// host declares a face command unavailable, it never fails it). A `Handler` need never hides a command: it is
/// on *the peer the command addresses*, a parameter, so it is only marked ([`Palette::elsewhere`]).
pub fn offered(needs: Needs) -> bool {
    !matches!(needs, Needs::Face(_) | Needs::Host("tails"))
}

/// Everything the palette offers, in the registry's order. `windows` is the host's catalog with each window's
/// description line, for parameters of [`Kind::Window`].
pub fn entries(registry: &Registry, windows: &[(&str, Option<String>)]) -> Vec<Entry> {
    let mut out = Vec::new();
    for c in registry.commands() {
        if !offered(c.needs) {
            continue;
        }
        if c.subcommands.is_empty() {
            push(&mut out, c.name.to_string(), c, handler_of(c, c), windows);
        } else {
            for s in c.subcommands.iter().filter(|s| offered(s.needs)) {
                push(&mut out, format!("{} {}", c.name, s.name), s, handler_of(c, s), windows);
            }
        }
    }
    out
}

/// The handler a command needs, its verb's or its sub-op's (a sub-op inherits its verb's needs).
fn handler_of(verb: &Command, record: &Command) -> Option<&'static str> {
    match (verb.needs, record.needs) {
        (Needs::Handler(h), _) | (_, Needs::Handler(h)) => Some(h),
        _ => None,
    }
}

fn required(params: &[entity_shell::Param]) -> usize {
    params.iter().filter(|p| p.required && !p.is_flag()).count()
}

/// One command's entries: expanded over its first parameter when that parameter's values are enumerable, and the
/// unexpanded line too when that parameter is optional (bare `open` lists the windows).
fn push(out: &mut Vec<Entry>, line: String, c: &Command, handler: Option<&'static str>, windows: &[(&str, Option<String>)]) {
    let first = c.params.iter().find(|p| !p.is_flag());
    let values: Vec<(String, Option<String>)> = match first.and_then(|p| p.kind) {
        Some(Kind::Window) => windows.iter().map(|(n, d)| (n.to_string(), d.clone())).collect(),
        Some(Kind::Choice(words)) => words.iter().map(|w| (w.to_string(), None)).collect(),
        _ => Vec::new(),
    };
    let after_first = first.map_or(0, |p| usize::from(p.required));
    if values.is_empty() || first.is_some_and(|p| !p.required) {
        out.push(Entry { line: line.clone(), summary: c.summary.to_string(), effect: c.effect, complete: required(c.params) == 0, handler });
    }
    let rest_required = required(c.params) - after_first;
    for (value, about) in values {
        out.push(Entry {
            line: format!("{line} {value}"),
            summary: about.filter(|d| !d.is_empty()).unwrap_or_else(|| c.summary.to_string()),
            effect: c.effect,
            complete: rest_required == 0,
            handler,
        });
    }
}

/// What a typed line is, by the registry: its consent class, whether its required parameters are all given, and
/// whether this face can run it. `None`: the first word names no command.
///
/// The class is the sub-op's when the line names one; the verb's own (*what it does with none*) when no second
/// word is given; and `strongest_effect` when a second word names no sub-op the record knows — a face that cannot
/// see which sub-op will run assumes the strongest (`Command::strongest_effect`).
pub fn classify(registry: &Registry, line: &str) -> Option<Typed> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let cmd = registry.lookup(words.first()?)?;
    let (record, given, available) = if cmd.subcommands.is_empty() {
        (Some(cmd), words.len() - 1, offered(cmd.needs))
    } else {
        match words.get(1) {
            None => (Some(cmd), 0, offered(cmd.needs)),
            Some(w) => match cmd.subcommand(w) {
                Some(s) => (Some(s), words.len() - 2, offered(cmd.needs) && offered(s.needs)),
                None => (None, words.len() - 1, offered(cmd.needs)),
            },
        }
    };
    let handler = handler_of(cmd, record.unwrap_or(cmd));
    Some(match record {
        Some(r) => Typed { effect: r.effect, complete: given >= required(r.params), available, handler },
        None => Typed { effect: cmd.strongest_effect(), complete: true, available, handler },
    })
}

/// [`classify`]'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typed {
    pub effect: Effect,
    pub complete: bool,
    pub available: bool,
    pub handler: Option<&'static str>,
}

/// What Enter (or a click) asks the host to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Run this line now.
    Run(String),
    /// Put this line in the input and wait: a required parameter is missing.
    Fill(String),
    /// The palette now shows the line and its class, and runs it on the next Enter.
    Ask,
    /// This face cannot run that command (`clear`, `tail`): say so, run nothing.
    Unavailable(String),
    /// Nothing selected.
    Nothing,
}

/// The palette's state while it is open. Built fresh each time it opens, so it never shows a stale catalog.
#[derive(Clone, Debug)]
pub struct Palette {
    registry: Registry,
    entries: Vec<Entry>,
    query: String,
    selected: usize,
    confirm: Option<Entry>,
    /// The binding paths installed on the palette's own peer, once read (`composition`, read when it opens).
    /// `None` until then: nothing is marked on a guess.
    bound: Option<Vec<String>>,
}

/// How many rows the palette shows at most.
pub const SHOWN: usize = 50;

impl Palette {
    pub fn new(registry: Registry, windows: &[(&str, Option<String>)]) -> Self {
        let entries = entries(&registry, windows);
        Self { registry, entries, query: String::new(), selected: 0, confirm: None, bound: None }
    }

    #[cfg(test)]
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The entry waiting for its second Enter, if any.
    pub fn confirming(&self) -> Option<&Entry> {
        self.confirm.as_ref()
    }

    /// What the palette's own peer has installed, by binding path (`composition::Bindings`' keys).
    pub fn set_bound(&mut self, bindings: Vec<String>) {
        self.bound = Some(bindings);
    }

    /// The handler `e` needs that **the palette's own peer does not carry**, when that is known. The entry stays
    /// offered and runs as typed: the need is on the peer the line addresses (`process show /{B}/…` runs on B),
    /// so this is a mark, never a refusal (§4b). `None` while the composition is unread.
    pub fn elsewhere(&self, e: &Entry) -> Option<&'static str> {
        let h = e.handler?;
        let bound = self.bound.as_ref()?;
        (!bound.iter().any(|b| b == h)).then_some(h)
    }

    pub fn set_query(&mut self, query: &str) {
        self.query = query.to_string();
        self.selected = 0;
        self.confirm = None;
    }

    /// The rows to show for the query, best first. A line the person typed that names a command, has arguments,
    /// and that no entry continues comes first, as itself: `cat /a/b` is offered as `cat /a/b`. While an entry
    /// still continues it (`open fil` → `open Files`), the person is choosing, not typing a line.
    pub fn visible(&self) -> Vec<Entry> {
        let q = self.query.trim();
        let lower = q.to_lowercase();
        let mut rows = Vec::new();
        if let Some(t) = classify(&self.registry, q) {
            let continued = self.entries.iter().any(|e| e.line.to_lowercase().starts_with(&lower));
            if !continued && q.contains(char::is_whitespace) {
                rows.push(Entry {
                    line: q.to_string(),
                    summary: String::new(),
                    effect: t.effect,
                    complete: t.complete,
                    handler: t.handler,
                });
            }
        }
        let words: Vec<&str> = lower.split_whitespace().collect();
        let mut scored: Vec<(u8, &Entry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let line = e.line.to_lowercase();
                let hay = format!("{line} {}", e.summary.to_lowercase());
                if !words.iter().all(|w| hay.contains(w)) {
                    return None;
                }
                let score = if line.starts_with(&lower) {
                    0
                } else if words.iter().all(|w| line.contains(w)) {
                    1
                } else {
                    2
                };
                Some((score, e))
            })
            .collect();
        scored.sort_by_key(|(s, _)| *s); // stable: the registry's order within a score
        rows.extend(scored.into_iter().map(|(_, e)| e.clone()));
        rows.truncate(SHOWN);
        rows
    }

    /// Move the selection, wrapping.
    pub fn step(&mut self, forward: bool) {
        let n = self.visible().len();
        if n == 0 {
            return;
        }
        self.confirm = None;
        self.selected = if forward { (self.selected + 1) % n } else { (self.selected + n - 1) % n };
    }

    pub fn select(&mut self, index: usize) {
        if index < self.visible().len() {
            self.selected = index;
            self.confirm = None;
        }
    }

    /// Enter: run, fill, ask, or refuse — by the entry's completeness, this face's availability and the effect
    /// class. A second Enter on an entry being asked about runs it.
    pub fn enter(&mut self) -> Outcome {
        if let Some(e) = self.confirm.take() {
            return Outcome::Run(e.line);
        }
        let Some(e) = self.visible().into_iter().nth(self.selected) else { return Outcome::Nothing };
        if classify(&self.registry, &e.line).is_some_and(|t| !t.available) {
            return Outcome::Unavailable(e.line);
        }
        if !e.complete {
            let line = format!("{} ", e.line);
            self.set_query(&line);
            return Outcome::Fill(line);
        }
        match e.effect {
            Effect::Navigate => Outcome::Run(e.line),
            Effect::Act | Effect::Destroy => {
                self.confirm = Some(e);
                Outcome::Ask
            }
        }
    }

    /// Esc: drop a pending confirm first; otherwise the palette closes (`true`).
    pub fn escape(&mut self) -> bool {
        self.confirm.take().is_none()
    }
}

/// ⭐ **The palette GOES TO a window; it does not stack one** (operator, 12-18: the Guide's *Open Settings*
/// *"keeps opening a new settings window instead of going to the one that exists"*). The `open` verb asks its
/// embedding to spawn, and a Shell window keeps that meaning — typing `open Shell` there is how a second one is
/// made. The palette, and the Guide that runs its steps through it (§5), are navigation: an `open` on the
/// palette's own peer becomes [`Action::OpenWindow`] — the open one is shown, whichever peer it is bound to, and
/// only when there is none is one spawned (the menu's Apps key and the File Manager links already work this way).
/// An `open … @peer` named a peer, so it stays a spawn on that peer, under the singleton setting as before.
pub fn as_navigation(action: crate::shell::action::Action, primary: &str) -> crate::shell::action::Action {
    use crate::shell::action::Action;
    match action {
        Action::SpawnWindow { type_name, peer_id, target: None } if peer_id.as_deref().is_none_or(|p| p == primary) => {
            Action::OpenWindow { type_name }
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use entity_shell::{Param, Section, Tier};

    fn windows() -> Vec<(&'static str, Option<String>)> {
        vec![("Files", Some("Your files.".into())), ("Entity Tree", Some("Browse the tree.".into())), ("Shell", None)]
    }

    fn palette() -> Palette {
        Palette::new(Registry::shell(), &windows())
    }

    fn lines(p: &Palette) -> Vec<String> {
        p.visible().into_iter().map(|e| e.line).collect()
    }

    /// The entries are the registry's: every offered command or sub-op has one, and nothing else is offered. A
    /// command this face cannot run is absent, never offered and failed.
    /// ⭐ **The palette's `open` goes to the open window** (operator 12-18). The real verb through the palette's own
    /// model, so a change on either side — the verb's request, or what the palette makes of it — shows here.
    #[test]
    fn the_palettes_open_shows_the_open_window_and_a_named_peer_still_spawns() {
        use crate::adapters::entity::peers::Peers;
        use crate::shell::action::Action;
        let peers = Peers::new_direct();
        let primary = peers.primary_peer_id().to_string();
        let model = crate::shell::views::shell::model::ShellModel::for_palette(primary.clone());
        model.handle_submit("open Settings", &peers, crate::shell::views::shell::model::PALETTE_RUNNER_ID, crate::adapters::entity::window_watch::WindowWatch::new().flag());
        let follow: Vec<Action> = model.drain_pending_actions().into_iter().map(|a| as_navigation(a, &primary)).collect();
        assert!(
            matches!(follow.as_slice(), [Action::OpenWindow { type_name: "Settings" }]),
            "the palette's `open Settings` must show the open one: {follow:?}"
        );

        let named = Action::SpawnWindow { type_name: "Settings", peer_id: Some("another-peer".into()), target: None };
        assert!(matches!(as_navigation(named, &primary), Action::SpawnWindow { .. }), "`@peer` named a peer: a spawn there");
        let aimed = Action::SpawnWindow {
            type_name: "Entity Tree",
            peer_id: None,
            target: Some(crate::base::entity_ref::EntityRef::live("x", "y")),
        };
        assert!(matches!(as_navigation(aimed, &primary), Action::SpawnWindow { .. }), "an aimed open keeps its address");
    }

    #[test]
    fn every_offered_command_and_sub_op_has_an_entry_and_nothing_else() {
        let r = Registry::shell();
        let es = entries(&r, &windows());
        for c in r.commands() {
            let words: Vec<String> = if c.subcommands.is_empty() {
                vec![c.name.to_string()]
            } else {
                c.subcommands.iter().filter(|s| offered(s.needs)).map(|s| format!("{} {}", c.name, s.name)).collect()
            };
            for w in words {
                let has = es.iter().any(|e| e.line == w || e.line.starts_with(&format!("{w} ")));
                assert_eq!(has, offered(c.needs), "`{w}`");
            }
        }
        for e in &es {
            let t = classify(&r, &e.line).unwrap_or_else(|| panic!("`{}` names no command", e.line));
            assert!(t.available, "`{}` is offered but this face cannot run it", e.line);
        }
        assert!(!es.iter().any(|e| e.line == "tail" || e.line.starts_with("tail ")));
    }

    /// `open`'s window parameter is enumerable, so each window is a complete entry carrying its own description;
    /// bare `open` stays, because the parameter is optional.
    #[test]
    fn a_window_parameter_expands_into_one_complete_entry_per_window() {
        let es = entries(&Registry::shell(), &windows());
        let files = es.iter().find(|e| e.line == "open Files").expect("open Files");
        assert_eq!(files.summary, "Your files.");
        assert!(files.complete);
        assert_eq!(files.effect, Effect::Navigate);
        assert!(es.iter().any(|e| e.line == "open Entity Tree"));
        // No description: the record's summary stands in.
        let shell = es.iter().find(|e| e.line == "open Shell").unwrap();
        assert!(!shell.summary.is_empty());
        assert!(es.iter().any(|e| e.line == "open"));
    }

    #[test]
    fn a_choice_parameter_expands_and_a_required_one_leaves_the_entry_incomplete() {
        const PICK: Command = Command::new(
            "pick",
            Tier::Application,
            Section::Host,
            Effect::Act,
            "Pick one.",
            &[Param::req("which", Kind::Choice(&["a", "b"])), Param::req("then", Kind::Text)],
            Needs::Peer,
        );
        let mut r = Registry::shell();
        r.register(PICK).unwrap();
        let es = entries(&r, &[]);
        let picks: Vec<&Entry> = es.iter().filter(|e| e.line.starts_with("pick")).collect();
        assert_eq!(picks.iter().map(|e| e.line.as_str()).collect::<Vec<_>>(), ["pick a", "pick b"]);
        assert!(picks.iter().all(|e| !e.complete), "`then` is still required");
    }

    #[test]
    fn a_query_narrows_by_every_word_and_puts_a_line_prefix_first() {
        let mut p = palette();
        p.set_query("open fil");
        assert_eq!(lines(&p).first().map(String::as_str), Some("open Files"));
        assert_eq!(p.enter(), Outcome::Run("open Files".into()), "a fragment is never run as a line");
        p.set_query("tree browse");
        assert!(lines(&p).contains(&"open Entity Tree".to_string()), "words match the summary too");
        p.set_query("zzzz-nothing");
        assert!(p.visible().is_empty());
    }

    /// Consent: navigate runs at once; act and destroy ask once and run on the second Enter; Esc drops the ask
    /// before it closes the palette.
    #[test]
    fn navigate_runs_act_and_destroy_ask_once() {
        let mut p = palette();
        p.set_query("open Files");
        assert_eq!(p.enter(), Outcome::Run("open Files".into()));

        p.set_query("put /a/b {}");
        assert_eq!(p.visible()[0].effect, Effect::Act);
        assert_eq!(p.enter(), Outcome::Ask, "an act asks once");
        assert_eq!(p.enter(), Outcome::Run("put /a/b {}".into()));

        p.set_query("peer delete x");
        assert_eq!(p.visible()[0].effect, Effect::Destroy);
        assert_eq!(p.enter(), Outcome::Ask);
        assert_eq!(p.confirming().map(|e| e.line.as_str()), Some("peer delete x"));
        assert!(!p.escape(), "the first Esc drops the ask");
        assert_eq!(p.confirming(), None);
        assert_eq!(p.enter(), Outcome::Ask);
        assert_eq!(p.enter(), Outcome::Run("peer delete x".into()));
        assert!(p.escape(), "with nothing asked, Esc closes");
    }

    #[test]
    fn a_missing_required_parameter_fills_the_line_instead_of_running() {
        let mut p = palette();
        p.set_query("cat");
        let first = p.visible().into_iter().next().unwrap();
        assert_eq!(first.line, "cat");
        assert_eq!(p.enter(), Outcome::Fill("cat ".into()));
        assert_eq!(p.query(), "cat ");
        p.set_query("cat /x/y");
        assert_eq!(p.visible()[0].line, "cat /x/y", "the typed line is offered as itself");
        assert_eq!(p.enter(), Outcome::Run("cat /x/y".into()));
    }

    /// A typed line takes its sub-op's class, the verb's own with no second word, and the strongest when the second
    /// word names no sub-op the record knows.
    #[test]
    fn a_typed_line_takes_its_sub_ops_class_or_the_strongest() {
        let r = Registry::shell();
        let peer = r.lookup("peer").unwrap();
        assert_eq!(classify(&r, "peer delete abc").unwrap().effect, Effect::Destroy);
        assert_eq!(classify(&r, "peer").unwrap().effect, peer.effect);
        assert_eq!(classify(&r, "peer frob").unwrap().effect, peer.strongest_effect());
        assert_eq!(classify(&r, "frobnicate"), None);
    }

    #[test]
    fn a_command_this_face_cannot_run_is_refused_without_running() {
        let mut p = palette();
        p.set_query("tail /a");
        assert_eq!(p.visible()[0].line, "tail /a");
        assert_eq!(p.enter(), Outcome::Unavailable("tail /a".into()));
    }

    /// A `Handler` need is read against the palette's own peer and only marks: unread, nothing is marked; read,
    /// exactly the entries whose handler is missing are marked, a typed line included; a marked entry still runs.
    #[test]
    fn a_handler_the_palettes_peer_lacks_marks_the_entry_and_never_refuses_it() {
        let r = Registry::shell();
        let needing: Vec<&'static str> = r
            .commands()
            .iter()
            .filter_map(|c| match c.needs {
                Needs::Handler(h) => Some(h),
                _ => None,
            })
            .collect();
        assert!(needing.len() >= 2, "the registry has handler needs to mark: {needing:?}");
        let (have, lack) = (needing[0], needing[1]);

        let mut p = palette();
        let es = p.visible();
        assert!(es.iter().all(|e| p.elsewhere(e).is_none()), "unread: nothing is marked on a guess");

        p.set_bound(vec![have.to_string(), "system/tree".into()]);
        let all = entries(&r, &windows());
        for e in &all {
            let want = e.handler.filter(|h| *h != have && *h != "system/tree");
            assert_eq!(p.elsewhere(e), want, "`{}`", e.line);
        }
        assert!(all.iter().any(|e| p.elsewhere(e) == Some(lack)), "a missing handler marks its entries");
        assert!(all.iter().any(|e| e.handler == Some(have) && p.elsewhere(e).is_none()), "a present one does not");

        let verb = r.commands().iter().find(|c| c.needs == Needs::Handler(lack)).unwrap();
        let sub = verb.subcommands.iter().find(|s| s.effect == Effect::Navigate && required(s.params) > 0).unwrap();
        let typed = format!("{} {} /remote/x", verb.name, sub.name);
        p.set_query(&typed);
        let row = p.visible().into_iter().next().unwrap();
        assert_eq!(row.line, typed);
        assert_eq!(p.elsewhere(&row), Some(lack), "a typed line is marked too");
        assert_eq!(p.enter(), Outcome::Run(typed), "and still runs: the need is on the peer it addresses");
    }

    #[test]
    fn the_selection_wraps_and_moving_it_drops_an_ask() {
        let mut p = palette();
        p.set_query("open");
        let n = p.visible().len();
        assert!(n > 2);
        p.step(false);
        assert_eq!(p.selected(), n - 1);
        p.step(true);
        assert_eq!(p.selected(), 0);
    }
}
