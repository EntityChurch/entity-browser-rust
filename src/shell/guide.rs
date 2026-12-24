//! ⭐ **The User Guide's pages, as data** (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5, `B-391`).
//!
//! The operator, 12-17: *"anyone who's there, I don't know what to do, they click the User Guide button and it sets
//! them off … the entry point to the discovery of the system."* And: *"the user guide will be composed from the tool
//! set that a power user would use."* So:
//!
//! - **It opens on Topics** (operator 12-21: *"by default, start with topics already selected"*). The top row holds the
//!   two top levels — Topics · FAQ & troubleshooting — and the search box; the glossary is the last card under Topics,
//!   and search is reached by typing, never a page a person is dropped onto (operator 12-21: *"it drops you in … a
//!   random list of terms"*). *Back* goes **up** one level ([`Page::up`]), never through a history.
//! - ⛔ **The shell is opt-in** (operator 12-21: *"people that want to see the shell can opt into it, not … force it on
//!   everyone"*): a task's shell lines, and a task only the shell does, show only once the person turns them on.
//! - **A topic** is the operator's own sections (12-17: apps · themes · peers · sharing and the network · developer
//!   and publishing · hosting your own · system and settings), plus *getting around*, the short tour.
//! - **A task card is a list of steps**, and a step that can be done for the person **names a command** — a shell
//!   line, run through the palette's own road (`Action::PaletteRun`), never a closure the Guide holds (§5, research
//!   §7e). ⛔ This first slice offers only **navigate** commands, which a Guide step may run unasked (§4's effect
//!   class): opening a window. A step that would change something is text until it can name its command and ask
//!   (`every_step_command_is_a_complete_navigate_line`).
//! - **The reference is derived**: each topic names the windows it is about, and each window's line is the one the
//!   menu and the palette already show (`i18n::window_description`) — never a second description.
//!
//! Every word is an i18n key (`guide.*`), so the pages are data a translation reaches. ◻ Pages a deployment or an
//! app contributes (§5) and the same pages rendered as a published site are later slices; this table is their shape.

/// The icon a topic, or the glossary's card, shows (drawn by `dom::icons::guide_icon`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Glossary,
    Start,
    Apps,
    Themes,
    Peers,
    Sharing,
    Making,
    Hosting,
    System,
    Tree,
}

/// One step of a task: what to do, and the command that does it for the person when there is one.
#[derive(Debug)]
pub struct Step {
    /// i18n key of the sentence.
    pub text: &'static str,
    /// ⭐ **A control the sentence names, by the control's own key** — `("theme", "settings.theme")` fills
    /// `{theme}`. So the Guide says what the button says in every language, and a renamed button renames the step.
    pub names: &'static [(&'static str, &'static str)],
    /// A complete **navigate** command line (`open Settings`), or `None` for a step only the person can take.
    pub does: Option<&'static str>,
}

impl Step {
    /// The sentence in the person's language, with each named control's own label in its slot.
    pub fn sentence(&self) -> String {
        let labels: Vec<(&str, String)> = self.names.iter().map(|(slot, key)| (*slot, crate::i18n::t(key, &[]))).collect();
        let args: Vec<(&str, &str)> = labels.iter().map(|(s, v)| (*s, v.as_str())).collect();
        crate::i18n::t(self.text, &args)
    }
}

/// A task card: a title and its steps (Diátaxis's *how-to*), and the same task **in the shell** where it has a form
/// there (operator 12-21: *"how to do it … through the windows, and what it looks like if you scripted it out with
/// the shell"*).
#[derive(Debug)]
pub struct Task {
    /// i18n key.
    pub title: &'static str,
    pub steps: &'static [Step],
    /// ⭐ **Lines a person types in the Shell window** for this task — shown, never run by the Guide (they need a
    /// Shell's peer and directory). Each is a complete command the registry knows
    /// (`every_shell_line_is_a_complete_command`) and **runs clean on a real peer**
    /// (`every_shell_line_runs_in_the_shell_without_an_error`). Read-only today: ⛔ a task the shell can only LOOK at
    /// says so in `shell_note` rather than showing a raw `put` that would not apply — *no command changes it* is a
    /// missing command, found (`MODEL-THE-TOOLSET-COMMANDS-FACES-AND-NOTICES` §5).
    pub shell: &'static [&'static str],
    /// i18n key of a line under the shell lines: what the shell can and cannot do for this task.
    pub shell_note: Option<&'static str>,
    /// ⛔ **A task only the shell does** — shown, with its steps, only when the person has turned the shell on.
    pub shell_only: bool,
}

impl Task {
    /// Does this task show anything only for a person who turned the shell on?
    pub fn has_shell(&self) -> bool {
        self.shell_only || !self.shell.is_empty() || self.shell_note.is_some()
    }
}

/// A task with no shell form.
const fn task(title: &'static str, steps: &'static [Step]) -> Task {
    Task { title, steps, shell: &[], shell_note: None, shell_only: false }
}

/// A task and its lines in the shell.
const fn task_sh(title: &'static str, steps: &'static [Step], shell: &'static [&'static str], shell_note: Option<&'static str>) -> Task {
    Task { title, steps, shell, shell_note, shell_only: false }
}

/// A task only the shell does: hidden until the person turns the shell on.
const fn task_shell_only(title: &'static str, steps: &'static [Step], shell: &'static [&'static str]) -> Task {
    Task { title, steps, shell, shell_note: None, shell_only: true }
}

/// One topic: an area of the app, its task cards and the windows it is about.
#[derive(Debug)]
pub struct Topic {
    /// Stable id — what a page key and a link name.
    pub id: &'static str,
    pub icon: Icon,
    /// i18n keys.
    pub title: &'static str,
    pub intro: &'static str,
    pub tasks: &'static [Task],
    /// Window type names (the registry's identity keys); their lines come from the window catalog.
    pub windows: &'static [&'static str],
}

/// One glossary entry: i18n keys of the word and what it means.
#[derive(Debug)]
pub struct Term {
    pub word: &'static str,
    pub means: &'static str,
}

const fn say(text: &'static str) -> Step {
    Step { text, names: &[], does: None }
}

const fn run(text: &'static str, line: &'static str) -> Step {
    Step { text, names: &[], does: Some(line) }
}

const fn run_naming(text: &'static str, names: &'static [(&'static str, &'static str)], line: &'static str) -> Step {
    Step { text, names, does: Some(line) }
}

/// The topics, in the order the Topics page shows them: the tour first, then what most people come for, and how it
/// works underneath (the tree) beside the making tools that show it.
pub const TOPICS: &[Topic] = &[
    Topic {
        id: "start",
        icon: Icon::Start,
        title: "guide.topic.start",
        intro: "guide.topic.start.intro",
        tasks: &[
            task("guide.task.open_window", &[Step {
                text: "guide.step.open_window",
                // The menu's own group names, so a renamed group renames the step (operator 12-21's four groups).
                names: &[("apps", "category.apps"), ("peers", "category.peers"), ("system", "category.system"), ("developer", "category.developer")],
                does: None,
            }]),
            // ⭐ What the palette runs is kept in a shell session, and *Open in Shell* shows it (operator 12-21).
            task("guide.task.palette", &[
                say("guide.step.palette"),
                run_naming("guide.step.palette_shell", &[("open", "palette.open_in_shell")], "open Shell"),
            ]),
            task("guide.task.notices", &[say("guide.step.notices")]),
            task("guide.task.keys", &[run_naming("guide.step.keys", &[("keybinds", "window.keybinds")], "open Keybinds")]),
        ],
        windows: &["User Guide", "Notifications", "Keybinds"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "apps",
        icon: Icon::Apps,
        title: "guide.topic.apps",
        intro: "guide.topic.apps.intro",
        tasks: &[
            task("guide.task.run_app", &[run("guide.step.run_app", "open Apps")]),
            task("guide.task.read_site", &[run("guide.step.read_site", "open Site Browser")]),
            task("guide.task.chat", &[run("guide.step.chat.connect", "open Peer Connections"), run("guide.step.chat.start", "open Chat")]),
            task("guide.task.follow", &[run_naming("guide.step.follow", &[("follow", "feed.follow"), ("post", "feed.compose.post")], "open Feed")]),
        ],
        // The File Manager first, as in the menu (operator 12-21: *"the central hub"*).
        windows: &["Files", "Apps", "Programs", "Chat", "Feed", "Site Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "themes",
        icon: Icon::Themes,
        title: "guide.topic.themes",
        intro: "guide.topic.themes.intro",
        tasks: &[
            task_sh(
                "guide.task.change_theme",
                &[run_naming("guide.step.change_theme", &[("appearance", "settings.appearance"), ("theme", "settings.theme")], "open Settings")],
                &["cat @system/app/entity-browser/settings/ui"],
                Some("guide.shell.settings_note"),
            ),
            task_sh(
                "guide.task.make_theme",
                &[run_naming(
                    "guide.step.make_theme",
                    &[("app", "theme.tab.desktop"), ("site", "theme.tab.site"), ("from", "theme.new_from")],
                    "open Theme Editor",
                )],
                &["ls @system/app/entity-browser/themes/", "ls @system/app/entity-browser/site-themes/"],
                Some("guide.shell.themes_note"),
            ),
            task("guide.task.edit_site_theme", &[run_naming(
                "guide.step.edit_site_theme",
                &[("sheet", "theme.site.sheet"), ("text", "theme.site.text"), ("save", "theme.site.save_text")],
                "open Theme Editor",
            )]),
            task_sh(
                "guide.task.theme_your_site",
                &[run_naming("guide.step.theme_your_site", &[("site_theme", "siteeditor.theme")], "open Site Creator")],
                &["ls @system/sites/"],
                None,
            ),
            task("guide.task.read_in_theme", &[run_naming(
                "guide.step.read_in_theme",
                &[("show_in", "sitedir.show_in"), ("own", "theme.site_theme")],
                "open Site Browser",
            )]),
        ],
        windows: &["Settings", "Theme Editor", "Site Creator", "Site Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "peers",
        icon: Icon::Peers,
        title: "guide.topic.peers",
        intro: "guide.topic.peers.intro",
        // ⭐ The menu's Peer Management group, in its order: My Peers first (operator 12-21: *"the main window"*).
        tasks: &[
            task("guide.task.my_peers", &[run("guide.step.my_peers", "open System Overview")]),
            task("guide.task.meet", &[run("guide.step.meet", "open Peer Connections")]),
            task_sh("guide.task.add_peer", &[run_naming("guide.step.add_peer", &[("add", "peers.add_a_peer")], "open Peers")], &["peer list"], None),
            task("guide.task.identities", &[run("guide.step.identities", "open Key Manager")]),
        ],
        windows: &["System Overview", "Peer Connections", "Sharing", "Peers", "Key Manager"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "sharing",
        icon: Icon::Sharing,
        title: "guide.topic.sharing",
        intro: "guide.topic.sharing.intro",
        tasks: &[
            task("guide.task.share_folder", &[run_naming("guide.step.share_folder", &[("share", "files.share_with")], "open Files")]),
            task("guide.task.who_sees", &[run("guide.step.who_sees", "open Sharing")]),
            task("guide.task.get_file", &[run("guide.step.get_file", "open File Transfer")]),
        ],
        windows: &["Files", "File Transfer", "Sharing", "Registry Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "tree",
        icon: Icon::Tree,
        title: "guide.topic.tree",
        intro: "guide.topic.tree.intro",
        tasks: &[
            task_sh(
                "guide.task.see_tree",
                &[run("guide.step.see_tree", "open Entity Tree")],
                &["ls @system/", "ls @system/app/entity-browser/"],
                None,
            ),
            task_sh(
                "guide.task.where_kept",
                &[say("guide.step.where_kept")],
                &["ls @system/app/entity-browser/settings/", "ls @system/sites/", "ls @system/files/", "ls @system/app/feed/"],
                None,
            ),
            task_shell_only(
                "guide.task.read_entity",
                &[run("guide.step.read_entity", "open Shell")],
                &["cat @system/app/entity-browser/settings/ui"],
            ),
            task_shell_only("guide.task.name_peer", &[say("guide.step.name_peer")], &["pwd", "peer list"]),
        ],
        windows: &["Entity Tree", "Shell", "Query Console"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "making",
        icon: Icon::Making,
        title: "guide.topic.making",
        intro: "guide.topic.making.intro",
        tasks: &[
            task("guide.task.make_site", &[run("guide.step.make_site", "open Site Creator")]),
            task_sh("guide.task.shell", &[run("guide.step.shell", "open Shell")], &["help", "help ls"], None),
        ],
        windows: &[
            "Site Creator", // i18n-ignore — window identity key
            "Repositories", // i18n-ignore — window identity key
            "Builds",
            "Shell",
            "Entity Tree", // i18n-ignore — window identity key
            "Execute Console", // i18n-ignore — window identity key
            "Query Console", // i18n-ignore — window identity key
            "Event Log", // i18n-ignore — window identity key
            "Chain Trace", // i18n-ignore — window identity key
            "Path Tap", // i18n-ignore — window identity key
            "Wire Recorder", // i18n-ignore — window identity key
            "Content Stream", // i18n-ignore — window identity key
        ],
    },
    Topic {
        id: "hosting",
        icon: Icon::Hosting,
        title: "guide.topic.hosting",
        intro: "guide.topic.hosting.intro",
        tasks: &[
            task("guide.task.native_peer", &[run("guide.step.native_peer", "open System Overview")]),
            task("guide.task.terminal", &[run("guide.step.terminal", "open Terminal")]),
        ],
        windows: &["System Overview", "Terminal"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "system",
        icon: Icon::System,
        title: "guide.topic.system",
        intro: "guide.topic.system.intro",
        tasks: &[
            task("guide.task.preferences", &[run("guide.step.preferences", "open Settings")]),
            task("guide.task.space", &[run("guide.step.space", "open Storage")]),
        ],
        windows: &["Settings", "Storage", "System Monitor", "Access Log"], // i18n-ignore — window identity keys
    },
];

/// The glossary, in no order: the page sorts by the translated word.
pub const GLOSSARY: &[Term] = &[
    Term { word: "guide.term.peer", means: "guide.term.peer.means" },
    Term { word: "guide.term.native_peer", means: "guide.term.native_peer.means" },
    Term { word: "guide.term.tree", means: "guide.term.tree.means" },
    Term { word: "guide.term.window", means: "guide.term.window.means" },
    Term { word: "guide.term.permission", means: "guide.term.permission.means" },
    Term { word: "guide.term.site", means: "guide.term.site.means" },
    Term { word: "guide.term.publish", means: "guide.term.publish.means" },
    Term { word: "guide.term.feed", means: "guide.term.feed.means" },
    Term { word: "guide.term.registry", means: "guide.term.registry.means" },
    Term { word: "guide.term.command", means: "guide.term.command.means" },
    Term { word: "guide.term.palette", means: "guide.term.palette.means" },
    Term { word: "guide.term.theme", means: "guide.term.theme.means" },
    Term { word: "guide.term.app_theme", means: "guide.term.app_theme.means" },
    Term { word: "guide.term.site_theme", means: "guide.term.site_theme.means" },
    Term { word: "guide.term.entity", means: "guide.term.entity.means" },
    Term { word: "guide.term.path", means: "guide.term.path.means" },
];

/// ⭐ **One entry under FAQ & troubleshooting** (operator 12-21: *"troubleshooting and FAQ … that will populate"*):
/// what a person asks, and the answer as a [`Step`] — so an answer that a window settles carries its *Open …* button
/// by the same road as a task. **The list grows from what people actually hit**: an entry is added when a problem is
/// met, never written ahead of one. Each answer says only what the app does today (the copy it already shows: the
/// watchdog's snag, another tab owning storage, a meeting point chosen after load).
#[derive(Debug)]
pub struct Faq {
    /// i18n key of the question, in the person's words.
    pub question: &'static str,
    pub answer: Step,
}

/// Something is wrong — what people see when it is, and what to do.
pub const PROBLEMS: &[Faq] = &[
    Faq { question: "guide.faq.stuck", answer: say("guide.faq.stuck.a") },
    Faq { question: "guide.faq.other_tab", answer: say("guide.faq.other_tab.a") },
    Faq {
        question: "guide.faq.cant_reach",
        answer: run_naming("guide.faq.cant_reach.a", &[("connections", "window.peer_connections")], "open Peer Connections"),
    },
    Faq { question: "guide.faq.site_theme", answer: run("guide.faq.site_theme.a", "open Theme Editor") },
];

/// What people ask.
pub const QUESTIONS: &[Faq] = &[
    Faq {
        question: "guide.faq.where_data",
        answer: run_naming("guide.faq.where_data.a", &[("topic", "guide.topic.tree")], "open Entity Tree"),
    },
    // The answers the topics already give, by their keys: one sentence, one translation.
    Faq { question: "guide.faq.who_sees", answer: run("guide.step.who_sees", "open Sharing") },
    Faq { question: "guide.faq.find_window", answer: say("guide.step.palette") },
];

/// Every FAQ entry, problems first.
pub fn faq() -> impl Iterator<Item = &'static Faq> {
    PROBLEMS.iter().chain(QUESTIONS)
}

/// Which page the Guide shows. Its key is what the window keeps in the tree, so a reload comes back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    /// ⭐ Where the Guide opens (operator 12-21). A top level.
    #[default]
    Topics,
    Topic(&'static Topic),
    /// The words, the last card under Topics.
    Glossary,
    /// FAQ & troubleshooting. A top level.
    Help,
    /// The results of the top row's box. A top level, reached only by typing.
    Search,
}

impl PartialEq for Topic {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Topic {}

impl Page {
    /// The page's key: `topics`, `topic/{id}`, `glossary`, `help`, `search`.
    pub fn key(self) -> String {
        match self {
            Page::Topics => "topics".into(),
            Page::Topic(t) => format!("topic/{}", t.id),
            Page::Glossary => "glossary".into(),
            Page::Help => "help".into(),
            Page::Search => "search".into(),
        }
    }

    /// Back from a key. ⚠ **An unknown key is Topics** — a key a newer build wrote, a topic since removed, or the
    /// home page's `""` that builds before 12-21 kept, lands somewhere real.
    pub fn from_key(key: &str) -> Page {
        match key {
            "glossary" => Page::Glossary,
            "help" => Page::Help,
            "search" => Page::Search,
            k => k.strip_prefix("topic/").and_then(topic).map_or(Page::Topics, Page::Topic),
        }
    }

    /// A top level: what the top row's buttons and box go to, and where *Back* stops.
    pub fn is_top(self) -> bool {
        matches!(self, Page::Topics | Page::Help | Page::Search)
    }

    /// ⭐ **Where *Back* goes when nothing says otherwise: up one level** (operator 12-21: *"you'd think the back would
    /// just take you back to the … higher level menu"*). A topic or the glossary to Topics; FAQ and the results to
    /// Topics; Topics nowhere.
    pub fn up(self) -> Page {
        Page::Topics
    }
}

/// The topic `id`.
pub fn topic(id: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|t| t.id == id)
}

/// A step's button label: `open X` is *Open X*, in the person's language, by X's own title.
pub fn step_label(line: &str) -> String {
    match line.strip_prefix("open ") {
        Some(name) => crate::i18n::t("guide.open_window", &[("window", &crate::i18n::window_title(name))]),
        None => line.to_string(),
    }
}

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Where pressing it goes.
    pub page: Page,
    /// The heading shown — a topic's title, a task's, a word, a window's.
    pub title: String,
    /// The line under it.
    pub line: String,
}

/// **Search the whole Guide** in the person's language — topic titles and intros, task titles and steps, the
/// glossary, FAQ & troubleshooting, and the windows each topic names (their catalog line). Case-insensitive, every
/// word of the query must appear. A task or a window leads to its topic; a word to the glossary, an answer to FAQ.
/// ⛔ **Shell lines and shell-only tasks are searched only when `shell` is on** — a hit must lead to something the
/// person will see there. Empty query: nothing.
pub fn search(query: &str, shell: bool) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let matches = |hay: &str| {
        let hay = hay.to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    let t = |k: &str| crate::i18n::t(k, &[]);
    let mut out = Vec::new();
    for topic in TOPICS {
        let (title, intro) = (t(topic.title), t(topic.intro));
        if matches(&format!("{title} {intro}")) {
            out.push(Hit { page: Page::Topic(topic), title: title.clone(), line: intro.clone() });
        }
        for task in topic.tasks.iter().filter(|task| shell || !task.shell_only) {
            let head = t(task.title);
            let mut body: Vec<String> = task.steps.iter().map(Step::sentence).collect();
            // Its shell lines too, for a person who shows them: searching `cat` finds the task that types it.
            if shell {
                body.extend(task.shell.iter().map(|l| (*l).to_string()));
                body.extend(task.shell_note.map(t));
            }
            if matches(&format!("{head} {}", body.join(" "))) {
                out.push(Hit { page: Page::Topic(topic), title: head, line: title.clone() });
            }
        }
        for name in topic.windows {
            let (wt, about) = (crate::i18n::window_title(name), crate::i18n::window_description(name).unwrap_or_default());
            if matches(&format!("{wt} {about}")) {
                out.push(Hit { page: Page::Topic(topic), title: wt, line: about });
            }
        }
    }
    for term in GLOSSARY {
        let (word, means) = (t(term.word), t(term.means));
        if matches(&format!("{word} {means}")) {
            out.push(Hit { page: Page::Glossary, title: word, line: means });
        }
    }
    for entry in faq() {
        let (question, answer) = (t(entry.question), entry.answer.sentence());
        if matches(&format!("{question} {answer}")) {
            out.push(Hit { page: Page::Help, title: question, line: answer });
        }
    }
    // A window two topics name is one result, under the first.
    let mut seen = std::collections::HashSet::new();
    out.retain(|h| seen.insert((h.title.clone(), h.line.clone())));
    out
}

/// The glossary in the person's language, sorted by the word as they read it.
pub fn glossary() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> =
        GLOSSARY.iter().map(|g| (crate::i18n::t(g.word, &[]), crate::i18n::t(g.means, &[]))).collect();
    v.sort_by_key(|(w, _)| w.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::command_palette::classify;
    use entity_shell::Effect;

    fn keys() -> Vec<&'static str> {
        let mut k = Vec::new();
        for topic in TOPICS {
            k.extend([topic.title, topic.intro]);
            for task in topic.tasks {
                k.push(task.title);
                k.extend(task.steps.iter().map(|s| s.text));
                k.extend(task.steps.iter().flat_map(|s| s.names.iter().map(|(_, key)| *key)));
                k.extend(task.shell_note);
            }
        }
        for g in GLOSSARY {
            k.extend([g.word, g.means]);
        }
        for f in faq() {
            k.extend([f.question, f.answer.text]);
            k.extend(f.answer.names.iter().map(|(_, key)| *key));
        }
        k
    }

    /// Every word on a page is in the catalog: a missing key would show the key itself to a person.
    #[test]
    fn every_guide_key_has_english_text() {
        let have: std::collections::HashSet<&str> = crate::i18n::en_keys_with_prefix("").into_iter().collect();
        let missing: Vec<&str> = keys().into_iter().filter(|k| !have.contains(k)).collect();
        assert!(missing.is_empty(), "guide keys with no English text: {missing:?}");
    }

    /// ⭐ **A step that does something names a command the registry knows, complete, and *navigate*** (§5: *offer
    /// to do it, by naming a command*; §4: a navigate command may run unasked). And an `open` names a window that
    /// exists. A step that needs a command we lack is a missing command, found — it is text until the command
    /// exists, never a closure in the Guide.
    #[test]
    fn every_step_command_is_a_complete_navigate_line() {
        let registry = crate::shell::views::shell::model::registry();
        let steps = TOPICS.iter().flat_map(|t| t.tasks).flat_map(|t| t.steps).chain(faq().map(|f| &f.answer));
        for line in steps.filter_map(|s| s.does) {
            let typed = classify(&registry, line).unwrap_or_else(|| panic!("{line}: no such command"));
            assert_eq!(typed.effect, Effect::Navigate, "{line}: a Guide step may only navigate unasked");
            assert!(typed.complete, "{line}: a required parameter is missing");
            assert!(typed.available, "{line}: the palette's road cannot run it");
            if let Some(name) = line.strip_prefix("open ") {
                assert_eq!(
                    crate::shell::views::shell::model::resolve_window_name(name),
                    Some(name),
                    "{line}: not a window's exact name"
                );
            }
        }
    }


    /// ⭐ **Every window the menu offers lives in some topic** — so a new window is red until the Guide says where
    /// a person meets it (AP77: the population is the registry's, never recalled). And every window a topic names
    /// is registered.
    #[test]
    fn every_offered_window_is_in_a_topic_and_every_named_one_exists() {
        let named: std::collections::HashSet<&str> = TOPICS.iter().flat_map(|t| t.windows.iter().copied()).collect();
        let offered: Vec<&str> = crate::shell::windowing::window_registry::window_groups()
            .into_iter()
            .flat_map(|(_, names)| names)
            .collect();
        let missing: Vec<&&str> = offered.iter().filter(|n| !named.contains(**n)).collect();
        assert!(missing.is_empty(), "windows the menu offers that no Guide topic names: {missing:?}");
        let registered = crate::shell::views::shell::model::window_types();
        for n in &named {
            assert!(registered.contains(n), "a Guide topic names {n:?}, which is not a registered window");
        }
    }

    /// ⭐ **A shell line the Guide shows is a command the registry knows, complete** — so a renamed verb or a dropped
    /// parameter turns the Guide red, not the person who types what it says. Read-only (*navigate*) today: a line that
    /// would change something waits until the command that does it properly exists (`Task::shell`).
    #[test]
    fn every_shell_line_is_a_complete_command() {
        let registry = crate::shell::views::shell::model::registry();
        let mut n = 0;
        for topic in TOPICS {
            for task in topic.tasks {
                for line in task.shell {
                    let typed = classify(&registry, line).unwrap_or_else(|| panic!("{line}: no such command"));
                    assert!(typed.complete, "{line}: a required parameter is missing");
                    assert_eq!(typed.effect, Effect::Navigate, "{line}: the Guide shows only lines that read, today");
                    n += 1;
                }
            }
        }
        assert!(n > 0, "the Guide shows no shell line");
    }

    /// ⭐⭐ **And it RUNS: every shell line typed into a Shell on a peer that has what the Guide is about — settings,
    /// a theme of each kind, a site — answers without an error.** Parsing is not enough: a path the Guide names that
    /// is not where the data lives parses fine and prints *not found* to the person who trusted it.
    #[tokio::test]
    async fn every_shell_line_runs_in_the_shell_without_an_error() {
        use crate::shell::views::shell::model::ShellModel;
        let peers = crate::adapters::entity::peers::Peers::new_direct();
        let pid = peers.primary_peer_id().to_string();
        let app = crate::app_paths::APP_ID;
        let rec = |ty: &str| entity_entity::Entity::new(ty, entity_ecf::to_ecf(&entity_ecf::Value::Map(vec![]))).unwrap();
        // What a person who did the tasks has: the settings record, a theme of each kind, a site, a file, a post.
        crate::shell::views::settings::model::set_app_theme(&peers, &pid, "dark");
        peers.seed_write(&pid, crate::app_paths::user_theme_path(app, &pid, "mine"), rec("app/theme"));
        peers.seed_write(&pid, crate::app_paths::user_site_theme_path(app, &pid, "mine"), rec("app/theme"));
        peers.seed_write(&pid, crate::domain::content_site::paths::manifest_path(&pid, "blog"), rec("app/site"));
        peers.seed_write(&pid, format!("/{pid}/files/f1/.folder"), rec("app/folder"));
        peers.seed_write(&pid, format!("/{pid}/app/feed/p1"), rec("app/post"));
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;

        for topic in TOPICS {
            for task in topic.tasks {
                for line in task.shell {
                    let model = ShellModel::new(1, pid.clone());
                    model.handle_submit(line, &peers, 1, crate::adapters::entity::window_watch::WindowWatch::new().flag());
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                    let s = model.state_snapshot();
                    let errors: Vec<String> = s
                        .scrollback
                        .iter()
                        .filter(|l| l.is_error())
                        .map(|l| l.render_text())
                        .collect();
                    assert!(errors.is_empty(), "`{line}` ({}): {errors:?}", task.title);
                    assert!(s.scrollback.len() > 1, "`{line}` printed nothing");
                }
            }
        }
    }

    #[test]
    fn topic_ids_are_unique_and_a_page_key_round_trips() {
        let mut ids = std::collections::HashSet::new();
        for t in TOPICS {
            assert!(ids.insert(t.id), "duplicate topic id {}", t.id);
            assert_eq!(Page::from_key(&Page::Topic(t).key()), Page::Topic(t));
        }
        for p in [Page::Topics, Page::Glossary, Page::Help, Page::Search] {
            assert_eq!(Page::from_key(&p.key()), p);
        }
        assert_eq!(Page::default(), Page::Topics, "the Guide opens on Topics (operator 12-21)");
        assert_eq!(Page::from_key(""), Page::Topics, "the old home page's key lands on Topics");
        assert_eq!(Page::from_key("topic/gone"), Page::Topics, "a removed topic lands on Topics");
        assert_eq!(Page::from_key("from-a-newer-build"), Page::Topics);
    }

    #[test]
    fn search_finds_a_task_a_window_and_a_word_and_nothing_for_nothing() {
        assert!(search("   ", false).is_empty());
        let hits = search("theme", false);
        assert!(hits.iter().any(|h| h.page == Page::Topic(topic("themes").unwrap())), "{hits:?}");
        assert!(hits.iter().any(|h| h.page == Page::Glossary), "the glossary's *Theme*: {hits:?}");
        let hits = search("terminal", false);
        assert!(hits.iter().any(|h| h.page == Page::Topic(topic("hosting").unwrap())), "{hits:?}");
        assert!(search("zzqx-nothing", false).is_empty());
        assert!(search("reload", false).iter().any(|h| h.page == Page::Help), "an answer in FAQ & troubleshooting");
    }

    /// ⛔ **The shell is opt-in, in search too** (operator 12-21): a shell line finds nothing until the person has
    /// turned the shell on — a hit must lead to something they will see — and then finds its task.
    #[test]
    fn search_finds_shell_lines_only_with_the_shell_on() {
        let tree = Page::Topic(topic("tree").unwrap());
        assert!(!search("pwd", false).iter().any(|h| h.page == tree), "a shell-only task surfaced with the shell off");
        assert!(!search("site-themes", false).iter().any(|h| h.page != Page::Glossary), "a shell line surfaced with the shell off");
        assert!(search("pwd", true).iter().any(|h| h.page == tree));
        assert!(search("site-themes", true).iter().any(|h| h.page == Page::Topic(topic("themes").unwrap())));
    }

    /// A topic carries a shell toggle only when it has something to show with it, and a shell-only task has lines.
    #[test]
    fn a_shell_only_task_has_lines() {
        for task in TOPICS.iter().flat_map(|t| t.tasks).filter(|t| t.shell_only) {
            assert!(!task.shell.is_empty(), "{}: shell-only with no line to show", task.title);
        }
    }

    /// A step that names a control fills every slot: no `{theme}` reaches a person.
    #[test]
    fn a_step_naming_a_control_says_its_label() {
        for step in TOPICS.iter().flat_map(|t| t.tasks).flat_map(|t| t.steps).chain(faq().map(|f| &f.answer)) {
            let said = step.sentence();
            assert!(!said.contains('{'), "{}: an unfilled slot in {said:?}", step.text);
        }
        let theme = TOPICS.iter().flat_map(|t| t.tasks).flat_map(|t| t.steps).find(|s| s.text == "guide.step.change_theme");
        assert!(theme.unwrap().sentence().contains(&crate::i18n::t("settings.appearance", &[])));
    }

    #[test]
    fn a_step_label_is_the_window_title() {
        // The slot's value is bidi-isolated by `i18n::t` (right in an RTL sentence); the words are what count.
        assert_eq!(step_label("open Theme Editor").replace(['\u{2068}', '\u{2069}'], ""), "Open Theme Editor");
    }
}
