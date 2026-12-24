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

/// ⭐ **One guide: the layer between a topic and its steps** (operator 12-22: *"topics then breaks into guides, and
/// then that breaks into the individual things … we're missing a layer of hierarchy"*). A topic is an area; a guide
/// is one thing in it explained — **how it works first** (`body`, Diátaxis's *explanation*), then the task cards that
/// do it. Every paragraph says only what the app does today, in the words its windows already use.
#[derive(Debug)]
pub struct Guide {
    /// Stable id within its topic — what a page key names (`topic/{topic}/{guide}`).
    pub id: &'static str,
    /// i18n keys: the title, and the one line its card shows on the topic page.
    pub title: &'static str,
    pub line: &'static str,
    /// The paragraphs, in order. A [`Step`] so a paragraph can name a control by its own label; never a command.
    pub body: &'static [Step],
    pub tasks: &'static [Task],
}

impl Guide {
    /// Does this guide show anything only for a person who turned the shell on?
    pub fn has_shell(&self) -> bool {
        self.tasks.iter().any(Task::has_shell)
    }
}

/// One topic: an area of the app, its guides and the windows it is about.
#[derive(Debug)]
pub struct Topic {
    /// Stable id — what a page key and a link name.
    pub id: &'static str,
    pub icon: Icon,
    /// i18n keys.
    pub title: &'static str,
    pub intro: &'static str,
    /// ⭐ **A topic with ONE guide shows it on the topic's own page** — a card leading to the only thing under it is a
    /// click that says nothing (`Topic::single`).
    pub guides: &'static [Guide],
    /// Window type names (the registry's identity keys); their lines come from the window catalog.
    pub windows: &'static [&'static str],
}

impl Topic {
    /// The guide this topic's page shows in place, when it has only one.
    pub fn single(&self) -> Option<&'static Guide> {
        match self.guides {
            [only] => Some(only),
            _ => None,
        }
    }

    /// Every task under this topic, guide by guide.
    #[cfg(test)]
    pub fn tasks(&self) -> impl Iterator<Item = &'static Task> {
        self.guides.iter().flat_map(|g| g.tasks)
    }
}

/// Every task in the Guide.
#[cfg(test)]
pub fn all_tasks() -> impl Iterator<Item = &'static Task> {
    TOPICS.iter().flat_map(Topic::tasks)
}

/// Every paragraph in the Guide.
#[cfg(test)]
pub fn all_paragraphs() -> impl Iterator<Item = &'static Step> {
    TOPICS.iter().flat_map(|t| t.guides).flat_map(|g| g.body)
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

const fn say_naming(text: &'static str, names: &'static [(&'static str, &'static str)]) -> Step {
    Step { text, names, does: None }
}

const fn run(text: &'static str, line: &'static str) -> Step {
    Step { text, names: &[], does: Some(line) }
}

const fn run_naming(text: &'static str, names: &'static [(&'static str, &'static str)], line: &'static str) -> Step {
    Step { text, names, does: Some(line) }
}

/// A guide with no paragraphs of its own: its card's line says what it is about.
const fn guide(id: &'static str, title: &'static str, line: &'static str, tasks: &'static [Task]) -> Guide {
    Guide { id, title, line, body: &[], tasks }
}

/// A guide that explains how its thing works before its tasks.
const fn guide_why(id: &'static str, title: &'static str, line: &'static str, body: &'static [Step], tasks: &'static [Task]) -> Guide {
    Guide { id, title, line, body, tasks }
}

/// The topics, in the order the Topics page shows them: the tour first, then what most people come for, and how it
/// works underneath (the tree) beside the making tools that show it.
pub const TOPICS: &[Topic] = &[
    Topic {
        id: "start",
        icon: Icon::Start,
        title: "guide.topic.start",
        intro: "guide.topic.start.intro",
        guides: &[guide("around", "guide.topic.start", "guide.topic.start.intro", &[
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
            // Arranging windows is its own guide, under System and settings; this points there.
            task("guide.task.arrange", &[run_naming("guide.step.arrange", &[("topic", "guide.topic.system")], "open Settings")]),
        ])],
        windows: &["User Guide", "Notifications", "Keybinds"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "apps",
        icon: Icon::Apps,
        title: "guide.topic.apps",
        intro: "guide.topic.apps.intro",
        guides: &[
            guide("run", "guide.g.apps_run", "guide.g.apps_run.line", &[
                task("guide.task.run_app", &[run("guide.step.run_app", "open Apps")]),
                task("guide.task.read_site", &[run("guide.step.read_site", "open Site Browser")]),
            ]),
            guide("people", "guide.g.apps_people", "guide.g.apps_people.line", &[
                task("guide.task.chat", &[run("guide.step.chat.connect", "open Peer Connections"), run("guide.step.chat.start", "open Chat")]),
                task("guide.task.follow", &[run_naming("guide.step.follow", &[("follow", "feed.follow"), ("post", "feed.compose.post")], "open Feed")]),
            ]),
        ],
        // The File Manager first, as in the menu (operator 12-21: *"the central hub"*).
        windows: &["Files", "Apps", "Programs", "Chat", "Feed", "Site Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "themes",
        icon: Icon::Themes,
        title: "guide.topic.themes",
        intro: "guide.topic.themes.intro",
        guides: &[
            guide("app", "guide.term.app_theme", "guide.term.app_theme.means", &[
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
            ]),
            guide("site", "guide.term.site_theme", "guide.term.site_theme.means", &[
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
            ]),
        ],
        windows: &["Settings", "Theme Editor", "Site Creator", "Site Browser"], // i18n-ignore — window identity keys
    },
    // ⭐ Peers, in four guides (operator 12-22: *"peers is pretty complicated … doesn't cover connections, doesn't
    // explain rendezvous, doesn't explain desktop versus peers, doesn't say anything about the different peer types"*).
    Topic {
        id: "peers",
        icon: Icon::Peers,
        title: "guide.topic.peers",
        intro: "guide.topic.peers.intro",
        guides: &[
            guide_why(
                "kinds",
                "guide.g.peer_kinds",
                "guide.g.peer_kinds.line",
                &[
                    say("guide.p.peer_kinds.what"),
                    say_naming("guide.p.peer_kinds.browser", &[("browser", "mypeers.kind_browser")]),
                    say_naming("guide.p.peer_kinds.computer", &[("computer", "mypeers.kind_computer")]),
                    say_naming("guide.p.peer_kinds.map", &[("network", "window.system_overview")]),
                ],
                &[
                    task("guide.task.my_peers", &[run("guide.step.my_peers", "open System Overview")]),
                    task("guide.task.identities", &[run("guide.step.identities", "open Key Manager")]),
                ],
            ),
            guide_why(
                "desktop",
                "guide.g.desktop",
                "guide.g.desktop.line",
                &[
                    say("guide.p.desktop.what"),
                    say("guide.p.desktop.browser"),
                    say_naming("guide.p.desktop.name", &[("its_name", "sysoverview.own_name"), ("network", "window.system_overview")]),
                ],
                &[task("guide.task.full_access", &[
                    run_naming(
                        "guide.step.full_access",
                        &[("connections", "window.peer_connections"), ("full", "peerconn.full_access")],
                        "open Peer Connections",
                    ),
                    run_naming(
                        "guide.step.full_access_back",
                        &[("network", "window.system_overview"), ("take", "peerconn.full_access_take")],
                        "open System Overview",
                    ),
                ])],
            ),
            guide_why(
                "connect",
                "guide.g.connect",
                "guide.g.connect.line",
                &[
                    say("guide.p.connect.node"),
                    say_naming("guide.p.connect.find", &[("connections", "window.peer_connections"), ("find", "peerconn.find_peers")]),
                    say_naming("guide.p.connect.meet", &[("meet", "peerconn.meet"), ("tag", "peerconn.meet_mode_tag"), ("lobby", "peerconn.meet_mode_lobby")]),
                    say("guide.p.connect.ice"),
                    say_naming("guide.p.connect.requests", &[("requests", "peerconn.requests"), ("connections", "window.peer_connections")]),
                ],
                &[
                    task("guide.task.connect_two", &[
                        run_naming("guide.step.connect_two.find", &[("find", "peerconn.find_peers")], "open Peer Connections"),
                        say_naming("guide.step.connect_two.save", &[("save", "peerconn.meet_remember"), ("name", "peerconn.name")]),
                        run_naming("guide.step.connect_two.share", &[("share", "files.share_with")], "open Files"),
                    ]),
                    task("guide.task.meet", &[run("guide.step.meet", "open Peer Connections")]),
                ],
            ),
            guide_why(
                "local",
                "guide.g.local_peers",
                "guide.g.local_peers.line",
                &[say("guide.p.local_peers")],
                &[task_sh("guide.task.add_peer", &[run_naming("guide.step.add_peer", &[("add", "peers.add_a_peer")], "open Peers")], &["peer list"], None)],
            ),
        ],
        windows: &["System Overview", "Peer Connections", "Sharing", "Peers", "Key Manager"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "sharing",
        icon: Icon::Sharing,
        title: "guide.topic.sharing",
        intro: "guide.topic.sharing.intro",
        guides: &[
            guide_why(
                "how",
                "guide.g.share_how",
                "guide.g.share_how.line",
                &[
                    say("guide.p.share.nothing"),
                    say_naming("guide.p.share.what", &[("permissions", "window.sharing")]),
                    say("guide.p.share.name"),
                    say_naming("guide.p.share.forget", &[("connections", "window.peer_connections"), ("stop", "sharing.stop_sharing"), ("permissions", "window.sharing")]),
                ],
                &[
                    task("guide.task.share_folder", &[run_naming("guide.step.share_folder", &[("share", "files.share_with")], "open Files")]),
                    task("guide.task.who_sees", &[run("guide.step.who_sees", "open Sharing")]),
                ],
            ),
            guide("files", "guide.g.share_files", "guide.g.share_files.line", &[
                task("guide.task.get_file", &[run("guide.step.get_file", "open File Transfer")]),
                task("guide.task.names", &[run("guide.step.names", "open Registry Browser")]),
            ]),
        ],
        windows: &["Files", "File Transfer", "Sharing", "Registry Browser"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "tree",
        icon: Icon::Tree,
        title: "guide.topic.tree",
        intro: "guide.topic.tree.intro",
        guides: &[guide("tree", "guide.topic.tree", "guide.topic.tree.intro", &[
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
        ])],
        windows: &["Entity Tree", "Shell", "Query Console"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "making",
        icon: Icon::Making,
        title: "guide.topic.making",
        intro: "guide.topic.making.intro",
        guides: &[guide("making", "guide.topic.making", "guide.topic.making.intro", &[
            task("guide.task.make_site", &[run("guide.step.make_site", "open Site Creator")]),
            task_sh("guide.task.shell", &[run("guide.step.shell", "open Shell")], &["help", "help ls"], None),
        ])],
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
        guides: &[guide("native", "guide.topic.hosting", "guide.topic.hosting.intro", &[
            task("guide.task.native_peer", &[run("guide.step.native_peer", "open System Overview")]),
            task("guide.task.terminal", &[run("guide.step.terminal", "open Terminal")]),
        ])],
        windows: &["System Overview", "Terminal"], // i18n-ignore — window identity keys
    },
    Topic {
        id: "system",
        icon: Icon::System,
        title: "guide.topic.system",
        intro: "guide.topic.system.intro",
        guides: &[
            // ⭐ The window arrangements (operator 12-22: *"we don't explain the windowing system … desk mode …
            // scrolling, I don't even know if you can change it on the phone"*). Each mode by its own label.
            guide_why(
                "windows",
                "guide.g.windows",
                "guide.g.windows.line",
                &[
                    say_naming(
                        "guide.p.windows.where",
                        &[("settings", "window.settings"), ("windows", "settings.windows"), ("arrangement", "settings.windowing_mode")],
                    ),
                    say_naming("guide.p.windows.scroll", &[("column", "settings.windowing_mode.stack"), ("row", "settings.windowing_mode.rows")]),
                    say_naming("guide.p.windows.one", &[("one", "settings.windowing_mode.desktop")]),
                    say_naming("guide.p.windows.tiled", &[("tiled", "settings.windowing_mode.tiled"), ("tile", "settings.tile_preset")]),
                    say_naming("guide.p.windows.desks", &[("desks", "settings.windowing_mode.desks")]),
                    say_naming("guide.p.windows.narrow", &[("column", "settings.windowing_mode.stack")]),
                    say_naming("guide.p.windows.new_at", &[("new_at", "settings.new_window_at"), ("list", "windows.open_windows")]),
                ],
                &[task("guide.task.arrange", &[run_naming(
                    "guide.step.arrange_settings",
                    &[("windows", "settings.windows"), ("arrangement", "settings.windowing_mode")],
                    "open Settings",
                )])],
            ),
            guide("prefs", "guide.g.prefs", "guide.g.prefs.line", &[
                task("guide.task.preferences", &[run("guide.step.preferences", "open Settings")]),
                task("guide.task.space", &[run("guide.step.space", "open Storage")]),
            ]),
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
    /// ⭐ One guide in a topic: how it works, then its tasks. Under its topic.
    Guide(&'static Topic, &'static Guide),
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

impl PartialEq for Guide {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.title == other.title
    }
}
impl Eq for Guide {}

impl Page {
    /// The page's key: `topics`, `topic/{id}`, `topic/{id}/{guide}`, `glossary`, `help`, `search`.
    pub fn key(self) -> String {
        match self {
            Page::Topics => "topics".into(),
            Page::Topic(t) => format!("topic/{}", t.id),
            Page::Guide(t, g) => format!("topic/{}/{}", t.id, g.id),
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
            // A guide its topic shows in place, or one since removed, is its topic (`Page::of_guide`).
            k => match k.strip_prefix("topic/").map(|rest| rest.split_once('/').unwrap_or((rest, ""))) {
                Some((t, g)) => match topic(t) {
                    Some(t) => t.guides.iter().find(|x| x.id == g).map_or(Page::Topic(t), |g| Page::of_guide(t, g)),
                    None => Page::Topics,
                },
                None => Page::Topics,
            },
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
        match self {
            Page::Guide(t, _) => Page::Topic(t),
            _ => Page::Topics,
        }
    }

    /// ⭐ **Where a guide is read**: its own page, or its topic's when the topic has only it ([`Topic::single`]).
    pub fn of_guide(topic: &'static Topic, guide: &'static Guide) -> Page {
        if topic.single().is_some() { Page::Topic(topic) } else { Page::Guide(topic, guide) }
    }

    /// The topic this page is in, if it is in one.
    #[cfg(test)]
    pub fn in_topic(self) -> Option<&'static Topic> {
        match self {
            Page::Topic(t) | Page::Guide(t, _) => Some(t),
            _ => None,
        }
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
/// guides and their paragraphs, the glossary, FAQ & troubleshooting, and the windows each topic names (their catalog
/// line). Case-insensitive, every word of the query must appear. A guide or a task leads to where the guide is read
/// ([`Page::of_guide`]), a window to its topic; a word to the glossary, an answer to FAQ.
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
        for g in topic.guides {
            let page = Page::of_guide(topic, g);
            let (head, line) = (t(g.title), t(g.line));
            let body: Vec<String> = g.body.iter().map(Step::sentence).collect();
            if topic.single().is_none() && matches(&format!("{head} {line} {}", body.join(" "))) {
                out.push(Hit { page, title: head.clone(), line: line.clone() });
            }
            // The line under a task's hit names where it is: the guide, or the topic that shows it in place.
            let under = if topic.single().is_some() { title.clone() } else { head.clone() };
            for task in g.tasks.iter().filter(|task| shell || !task.shell_only) {
                let head = t(task.title);
                let mut body: Vec<String> = task.steps.iter().map(Step::sentence).collect();
                // Its shell lines too, for a person who shows them: searching `cat` finds the task that types it.
                if shell {
                    body.extend(task.shell.iter().map(|l| (*l).to_string()));
                    body.extend(task.shell_note.map(t));
                }
                if matches(&format!("{head} {}", body.join(" "))) {
                    out.push(Hit { page, title: head, line: under.clone() });
                }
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
            for g in topic.guides {
                k.extend([g.title, g.line]);
                k.extend(g.body.iter().map(|s| s.text));
                k.extend(g.body.iter().flat_map(|s| s.names.iter().map(|(_, key)| *key)));
            }
            for task in topic.tasks() {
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
        assert!(all_paragraphs().all(|p| p.does.is_none()), "a guide's paragraph explains; a task's step does");
        let steps = all_tasks().flat_map(|t| t.steps).chain(faq().map(|f| &f.answer));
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
            for task in topic.tasks() {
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
            for task in topic.tasks() {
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
            assert!(!t.guides.is_empty(), "{}: a topic with no guide", t.id);
            let mut gids = std::collections::HashSet::new();
            for g in t.guides {
                assert!(gids.insert(g.id), "{}: duplicate guide id {}", t.id, g.id);
                assert!(!g.tasks.is_empty(), "{}/{}: a guide with nothing to do", t.id, g.id);
                let page = Page::of_guide(t, g);
                assert_eq!(Page::from_key(&page.key()), page, "{}/{}", t.id, g.id);
                assert_eq!(Page::from_key(&format!("topic/{}/{}", t.id, g.id)), page, "a guide's own key reads back");
                assert_eq!(page.in_topic(), Some(t));
            }
        }
        assert_eq!(Page::from_key("topic/peers/gone"), Page::Topic(topic("peers").unwrap()), "a removed guide is its topic");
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
        // ⭐ A guide's paragraph is found, and leads to the guide (operator 12-22: *"rendezvous"*, *"desk mode"*).
        let peers = topic("peers").unwrap();
        let connect = peers.guides.iter().find(|g| g.id == "connect").unwrap();
        assert!(search("rendezvous", false).iter().any(|h| h.page == Page::Guide(peers, connect)), "{:?}", search("rendezvous", false));
        let system = topic("system").unwrap();
        let desks = crate::i18n::t("settings.windowing_mode.desks", &[]);
        assert!(search(&desks, false).iter().any(|h| h.page.in_topic() == Some(system)), "the windows guide by a mode's name");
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
        let themes = topic("themes");
        assert!(!search("pwd", false).iter().any(|h| h.page == tree), "a shell-only task surfaced with the shell off");
        assert!(!search("site-themes", false).iter().any(|h| h.page != Page::Glossary), "a shell line surfaced with the shell off");
        assert!(search("pwd", true).iter().any(|h| h.page == tree));
        assert!(search("site-themes", true).iter().any(|h| h.page.in_topic() == themes));
    }

    /// A topic carries a shell toggle only when it has something to show with it, and a shell-only task has lines.
    #[test]
    fn a_shell_only_task_has_lines() {
        for task in all_tasks().filter(|t| t.shell_only) {
            assert!(!task.shell.is_empty(), "{}: shell-only with no line to show", task.title);
        }
    }

    /// A step that names a control fills every slot: no `{theme}` reaches a person.
    #[test]
    fn a_step_naming_a_control_says_its_label() {
        for step in all_tasks().flat_map(|t| t.steps).chain(all_paragraphs()).chain(faq().map(|f| &f.answer)) {
            let said = step.sentence();
            assert!(!said.contains('{'), "{}: an unfilled slot in {said:?}", step.text);
        }
        let theme = all_tasks().flat_map(|t| t.steps).find(|s| s.text == "guide.step.change_theme");
        assert!(theme.unwrap().sentence().contains(&crate::i18n::t("settings.appearance", &[])));
    }

    #[test]
    fn a_step_label_is_the_window_title() {
        // The slot's value is bidi-isolated by `i18n::t` (right in an RTL sentence); the words are what count.
        assert_eq!(step_label("open Theme Editor").replace(['\u{2068}', '\u{2069}'], ""), "Open Theme Editor");
    }
}
