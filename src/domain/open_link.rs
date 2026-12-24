//! **`?open=` — a link that opens something** (`B-134` increment 1,
//! `docs/plans/DESIGN-2026-11-12-a-…`).
//!
//! ⛔ **Public surface.** A `?`-query an operator is told to type is IN
//! (AGENTS.md), so every spelling here is a promise: additive, and a build that
//! cannot read a target opens nothing for it and says so — it never refuses the
//! page.
//!
//! ```text
//! ?open=<target>[&open=<target>…][&layout=<name>…]   steps, in the order written
//! <target> := app:<id>                     the app <id> in this person's own Apps list
//!           | app:<id>@<publisher-peer-id>  that publisher's <id>
//!           | entity+ref://<peer>/<path>    any address; `open_target::route` picks the window
//! ```
//!
//! ⭐ **One route.** The `app:` forms are spelling for the `entity+ref://` form
//! at `/app/application/releases/<id>`, so every target goes through
//! [`crate::domain::open_target::route`] — the table that already decides which window
//! shows an address — and lands as an **aim** (`WindowView::aim`).
//!
//! ⛔ **A link shapes what this visit shows and nothing else** (design §5): it
//! never mints a grant, adds a publisher, follows anybody, changes a setting or
//! runs a command. It is read when followed (boot, or a page link, `B-472`) and
//! never written anywhere — `?site=`'s stance.
//!
//! Pure, so `make test` reaches every arm on the native target (`AP79`).

use crate::base::entity_ref::EntityRef;

/// The query key.
pub const OPEN_PARAM: &str = "open";
/// The `app:` spelling's prefix.
pub const APP_PREFIX: &str = "app:";

/// One `open=` value, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenLink {
    /// Open `window_type` aimed at `target`.
    Window { window_type: &'static str, target: EntityRef },
    /// Read, and nothing opens for it — with why, for the log.
    Refused { value: String, why: &'static str },
}

/// The query key that applies a named layout (`B-134` increment 2).
pub const LAYOUT_PARAM: &str = "layout";

/// **One step** — design §4's vocabulary, the same whichever carrier it came
/// in: a link's query, the deployment document's `startup`, or a `layouts`
/// entry. `arrange`, `at` and `theme` are reserved and not here: `arrange`
/// would write the tile preset, a durable setting, which §5 keeps a link from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// One window, aimed — an `open=` value, unread.
    Open(String),
    /// A named step list from the deployment document's `layouts`.
    Layout(String),
}

/// Most windows one carrier may open (D4: a bounded interface). A link is
/// typed by somebody else, and a layout naming a layout is a loop away from
/// a page that never stops opening windows.
pub const MAX_OPENS: usize = 12;
/// How deep a `layout` may name another `layout`.
pub const MAX_DEPTH: usize = 4;

/// The `open=` and `layout=` steps in `search` (`?a=b&open=…`), **in the
/// order written** — the query string already is an ordered list of steps
/// (design §4). Every other key is somebody else's.
pub fn steps_from_query(search: &str) -> Vec<Step> {
    search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter_map(|(k, raw)| {
            // `+` is a space in a query (`application/x-www-form-urlencoded`),
            // but `entity+ref://` is spelled with one — so `+` is kept.
            let value = crate::base::percent::decode_lenient(raw).into_owned();
            match k {
                OPEN_PARAM => Some(Step::Open(value)),
                LAYOUT_PARAM => Some(Step::Layout(value.trim().to_string())),
                _ => None,
            }
        })
        .collect()
}

/// Steps from the deployment document: an array of one-key objects,
/// `[{"open": "app:sudoku"}, {"layout": "reading"}]`.
///
/// ⛔ **MUST-ignore-unknown** (design §1): a step this build does not know —
/// a reserved `arrange`, a later verb, a mistyped one — is returned in the
/// second list for the log, and the rest still run. Anything that is not an
/// array yields nothing.
pub fn steps_from_json(value: &serde_json::Value) -> (Vec<Step>, Vec<String>) {
    let mut steps = Vec::new();
    let mut ignored = Vec::new();
    for item in value.as_array().map(Vec::as_slice).unwrap_or_default() {
        let step = item.as_object().filter(|o| o.len() == 1).and_then(|o| {
            let (verb, v) = o.iter().next()?;
            let v = v.as_str()?.trim().to_string();
            match verb.as_str() {
                OPEN_PARAM => Some(Step::Open(v)),
                LAYOUT_PARAM => Some(Step::Layout(v)),
                _ => None,
            }
        });
        match step {
            Some(s) => steps.push(s),
            None => ignored.push(item.to_string()),
        }
    }
    (steps, ignored)
}

/// **Every window the steps open, in order** — `layout`s expanded from
/// `layouts`, each `open` read by [`one`]. A layout this document does not
/// declare, one that names itself, or one past [`MAX_DEPTH`] opens nothing and
/// says why; so does every `open` past [`MAX_OPENS`].
pub fn expand(steps: &[Step], layouts: &std::collections::BTreeMap<String, Vec<Step>>, me: &str) -> Vec<OpenLink> {
    fn walk(
        steps: &[Step],
        layouts: &std::collections::BTreeMap<String, Vec<Step>>,
        me: &str,
        trail: &mut Vec<String>,
        opened: &mut usize,
        out: &mut Vec<OpenLink>,
    ) {
        for step in steps {
            match step {
                Step::Open(value) => {
                    if *opened >= MAX_OPENS {
                        out.push(OpenLink::Refused { value: value.clone(), why: "more windows than one link may open" }); // i18n-ignore
                        continue;
                    }
                    let link = one(value, me);
                    if matches!(link, OpenLink::Window { .. }) {
                        *opened += 1;
                    }
                    out.push(link);
                }
                Step::Layout(name) => {
                    let value = format!("{LAYOUT_PARAM}:{name}");
                    let refused = |why| OpenLink::Refused { value: value.clone(), why };
                    match layouts.get(name) {
                        None => out.push(refused("no layout by that name in this site's deployment document")), // i18n-ignore
                        Some(_) if trail.contains(name) => out.push(refused("a layout that names itself")), // i18n-ignore
                        Some(_) if trail.len() >= MAX_DEPTH => out.push(refused("layouts nested too deep")), // i18n-ignore
                        Some(inner) => {
                            trail.push(name.clone());
                            walk(inner, layouts, me, trail, opened, out);
                            trail.pop();
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(steps, layouts, me, &mut Vec::new(), &mut 0, &mut out);
    out
}

/// Every `open=` and `layout=` in `search`, **in the order written**, each
/// read — with no `layouts` to expand against, so a `layout=` is refused.
/// `me` is this profile's own peer — what `app:<id>` with no publisher
/// addresses: *"the app `<id>` in my list"*.
#[cfg_attr(not(test), allow(dead_code))] // the no-document reading, pinned by tests; boot expands against the document
pub fn read(search: &str, me: &str) -> Vec<OpenLink> {
    expand(&steps_from_query(search), &std::collections::BTreeMap::new(), me)
}

/// Read one value.
pub fn one(value: &str, me: &str) -> OpenLink {
    let refused = |why| OpenLink::Refused { value: value.to_string(), why };
    let value = value.trim();
    let target = if let Some(rest) = value.strip_prefix(APP_PREFIX) {
        let (id, publisher) = match rest.split_once('@') {
            Some((id, p)) => (id, p.trim()),
            None => (rest, me),
        };
        if !crate::domain::apps::release::is_app_id(id) {
            return refused("not an app id"); // i18n-ignore — a log field
        }
        if publisher.is_empty() || publisher.contains('/') {
            return refused("names no publisher"); // i18n-ignore
        }
        EntityRef::live(publisher, format!("{}/releases/{id}", crate::domain::open_target::APPS_SEGMENT))
    } else {
        match crate::domain::open_target::parse(value) {
            Some(t) => t,
            None => return refused("not an entity reference"), // i18n-ignore
        }
    };
    match crate::domain::open_target::route(&target) {
        crate::domain::open_target::Routing::Viewer(window_type) => OpenLink::Window { window_type, target },
        crate::domain::open_target::Routing::Unaddressed => refused("a pin names bytes, not a place to open"), // i18n-ignore
        crate::domain::open_target::Routing::NoViewer { .. } => refused("no window shows that address"), // i18n-ignore
    }
}

/// **The link that opens app `id`** — what *Link to this app* shows.
///
/// `site_carries_it`: the publisher is one the SITE carries
/// ([`crate::domain::apps::sources::AppRoute::shared_by_the_site`]), so the bare
/// `app:<id>` opens it for anybody who visits this site — the short, shareable
/// form. Otherwise — the person's own apps, a publisher they added — the
/// publisher is named, because the bare form resolves against the visitor's
/// list, not the sharer's.
pub fn app_link(base: &str, id: &str, publisher: &str, site_carries_it: bool) -> String {
    let base = base.trim_end_matches('/');
    if site_carries_it {
        format!("{base}/?{OPEN_PARAM}={APP_PREFIX}{id}")
    } else {
        format!("{base}/?{OPEN_PARAM}={APP_PREFIX}{id}@{publisher}")
    }
}

/// ⭐ **The link half of a deployment document** — its `startup` steps and its
/// named `layouts` (`B-134` inc. 2), read as the client reads them. One
/// function, because the publisher reads its own document back through it
/// (D13: a `layout` naming one nobody declared is reported at publish, not
/// discovered by a visitor whose link opens nothing), and a second reader would
/// be a second answer. A step this build does not know is logged and skipped,
/// never a reason to drop the document; a blank layout name is no name.
pub fn deployment_links(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> (Vec<Step>, std::collections::BTreeMap<String, Vec<Step>>) {
    let steps = |what: &str, v: &serde_json::Value| {
        let (steps, ignored) = steps_from_json(v);
        for step in ignored {
            tracing::warn!(what, %step, "deployment config: a step this build does not know — ignored");
        }
        steps
    };
    let startup = obj.get("startup").map(|v| steps("startup", v)).unwrap_or_default();
    let mut layouts = std::collections::BTreeMap::new();
    if let Some(ls) = obj.get("layouts").and_then(|v| v.as_object()) {
        for (name, v) in ls {
            let name = name.trim();
            if !name.is_empty() {
                layouts.insert(name.to_string(), steps("layouts", v));
            }
        }
    }
    (startup, layouts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "2KMe";

    fn window(l: &OpenLink) -> (&'static str, String, String) {
        match l {
            OpenLink::Window { window_type, target: EntityRef::Live { peer, path, .. } } => (window_type, peer.clone(), path.clone()),
            other => panic!("expected a window, got {other:?}"),
        }
    }

    #[test]
    fn app_with_no_publisher_is_my_list() {
        let got = read("?open=app:sudoku", ME);
        assert_eq!(got.len(), 1);
        assert_eq!(window(&got[0]), ("Apps", ME.to_string(), "/app/application/releases/sudoku".to_string()));
    }

    #[test]
    fn app_at_a_publisher_names_them() {
        let got = read("open=app:sudoku@2KPub", ME);
        assert_eq!(window(&got[0]), ("Apps", "2KPub".to_string(), "/app/application/releases/sudoku".to_string()));
    }

    #[test]
    fn several_opens_keep_their_order_and_other_keys_are_ignored() {
        let got = read("?log=info&open=app:a&chrome=1&open=app:b", ME);
        let ids: Vec<String> = got.iter().map(|l| window(l).2).collect();
        assert_eq!(ids, vec!["/app/application/releases/a", "/app/application/releases/b"]);
    }

    #[test]
    fn a_general_reference_routes_through_the_table() {
        let got = read("?open=entity%2Bref%3A%2F%2F2KPub%2Fsites%2Fdemo", ME);
        assert_eq!(window(&got[0]).0, "Site Browser");
        let feed = one("entity+ref://2KPub/app/feed/index", ME);
        assert_eq!(window(&feed).0, "Feed");
    }

    #[test]
    fn what_cannot_be_opened_is_refused_and_says_why() {
        for (v, why) in [
            ("app:", "not an app id"),
            ("app:Not An Id", "not an app id"),
            ("app:x@", "names no publisher"),
            ("app:x@a/b", "names no publisher"),
            ("nonsense", "not an entity reference"),
            ("entity+ref://2KPub/nowhere/at/all", "no window shows that address"),
        ] {
            assert_eq!(one(v, ME), OpenLink::Refused { value: v.to_string(), why }, "{v}");
        }
    }

    /// Only the site's route earns the short form: an app the person added, or
    /// their own, is named — else the link opens nothing for the recipient.
    #[test]
    fn only_a_publisher_the_site_carries_gets_the_short_link() {
        use crate::domain::apps::sources::AppRoute;
        for (route, short) in
            [(AppRoute::Deployment, true), (AppRoute::Added, false), (AppRoute::Mine, false), (AppRoute::Person, false), (AppRoute::NoRoute, false)]
        {
            let link = app_link("https://example.org", "sudoku", "2KPub", route.shared_by_the_site());
            assert_eq!(!link.contains('@'), short, "{route:?}: {link}");
        }
    }

    fn layouts(json: &str) -> std::collections::BTreeMap<String, Vec<Step>> {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), steps_from_json(v).0)).collect()
    }

    /// ⭐ Increment 2: a `layout=` in a link expands the document's step list
    /// in place, between whatever `open=`s surround it.
    #[test]
    fn a_layout_in_a_link_opens_its_steps_in_place() {
        let ls = layouts(r#"{"reading": [{"open": "app:b"}, {"open": "app:c"}]}"#);
        let got = expand(&steps_from_query("?open=app:a&layout=reading&open=app:d"), &ls, ME);
        let ids: Vec<String> = got.iter().map(|l| window(l).2.rsplit('/').next().unwrap().to_string()).collect();
        assert_eq!(ids, ["a", "b", "c", "d"]);
    }

    #[test]
    fn a_layout_may_name_a_layout_but_not_itself_and_not_one_that_is_missing() {
        let ls = layouts(
            r#"{"outer": [{"layout": "inner"}, {"open": "app:x"}], "inner": [{"open": "app:y"}],
                "loop": [{"open": "app:z"}, {"layout": "loop"}]}"#,
        );
        let got = expand(&[Step::Layout("outer".into())], &ls, ME);
        assert_eq!(got.iter().map(|l| window(l).2).collect::<Vec<_>>(), ["/app/application/releases/y", "/app/application/releases/x"]);
        let looped = expand(&[Step::Layout("loop".into())], &ls, ME);
        assert_eq!(looped.len(), 2, "z once, then the loop refused: {looped:?}");
        assert_eq!(looped[1], OpenLink::Refused { value: "layout:loop".into(), why: "a layout that names itself" });
        assert!(matches!(&read("?layout=outer", ME)[0], OpenLink::Refused { why, .. } if why.starts_with("no layout")), "read has no document");
    }

    #[test]
    fn one_link_opens_at_most_max_opens_windows() {
        let q: String = (0..MAX_OPENS + 3).map(|i| format!("open=app:a{i}&")).collect();
        let got = read(&q, ME);
        assert_eq!(got.iter().filter(|l| matches!(l, OpenLink::Window { .. })).count(), MAX_OPENS);
        assert_eq!(got.len(), MAX_OPENS + 3, "the rest are refused, each said");
    }

    /// MUST-ignore-unknown: a reserved or mistyped verb is set aside, named for
    /// the log, and the steps around it still run.
    #[test]
    fn an_unknown_step_in_the_document_is_ignored_and_named() {
        let v: serde_json::Value =
            serde_json::from_str(r#"[{"open": "app:a"}, {"arrange": "grid"}, {"open": 3}, {"open": "app:b", "at": 1}, "app:c", {"layout": "x"}]"#).unwrap();
        let (steps, ignored) = steps_from_json(&v);
        assert_eq!(steps, [Step::Open("app:a".into()), Step::Layout("x".into())]);
        assert_eq!(ignored.len(), 4, "{ignored:?}");
        assert_eq!(steps_from_json(&serde_json::json!({"open": "app:a"})), (vec![], vec![]), "not an array: nothing");
    }

    #[test]
    fn the_link_a_person_copies_reads_back_as_the_same_app() {
        let short = app_link("https://example.org/", "sudoku", "2KPub", true);
        assert_eq!(short, "https://example.org/?open=app:sudoku");
        assert_eq!(window(&read(short.split_once('?').unwrap().1, ME)[0]).1, ME);
        let named = app_link("https://example.org", "sudoku", "2KPub", false);
        assert_eq!(window(&read(named.split_once('?').unwrap().1, ME)[0]).1, "2KPub");
    }
}
