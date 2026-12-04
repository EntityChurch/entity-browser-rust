//! **How this host reads an app's `tags`** — `B-146` §4–§6.
//!
//! APPLICATION DRAFT 7 am. 1 puts `tags: [tag]` on the release and on the
//! catalog entry: open, lowercase, and with only `maturity:` reserved. The
//! publisher picks the words; **the reading is ours** (operator, 2026-11-14 —
//! *"we're consumers"*), and this module is the whole of it:
//!
//! | a tag | is read as |
//! |---|---|
//! | `key:value` (both halves non-empty) | a **facet** — `key` names the axis |
//! | anything else | a bare **word** |
//!
//! Two facet keys mean something to this host:
//!
//! - **`category:`** — the category filter. [`category_of`] reads it **first**
//!   and falls back to the entry's own `category` field, so while a publisher's
//!   manifests carry no tags `category: "audio"` reads exactly as
//!   `category:audio` would, and the coarse chips (`apps::category`) — and the
//!   chip key a returning profile persisted — do not move.
//! - **`maturity:`** — `labs` and `debug` are marked on the card, and a
//!   `debug` app is left out of the default view ([`Maturity`]).
//!
//! ⚠ **A facet key this host does not know is ignored as a facet and still
//! searched** — the convention's *a prefix a host does not know is ignored*,
//! which is what makes reading `key:value` additive. [`matches_search`] runs
//! over every tag's whole text, known or not.
//!
//! Pure and native: no DOM, no tree. The window sequences it.

/// The one facet key that decides the category filter.
pub const CATEGORY: &str = "category";
/// The one facet key the convention reserves.
pub const MATURITY: &str = "maturity";

/// One tag, read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag<'a> {
    /// `key:value`. Split on the **first** `:`, so a value may itself carry one.
    Facet { key: &'a str, value: &'a str },
    /// A bare word — and also anything with an empty half (`:x`, `x:`), which
    /// names no axis and is read as the text it is rather than dropped.
    Word(&'a str),
}

/// Read one tag. See [`Tag`].
pub fn parse(tag: &str) -> Tag<'_> {
    match tag.split_once(':') {
        Some((key, value)) if !key.is_empty() && !value.is_empty() => Tag::Facet { key, value },
        _ => Tag::Word(tag),
    }
}

/// Normalize a tag list as it is read off a manifest or an entity: trimmed,
/// lowercased (the convention spells them lowercase, and a host that compared
/// case-sensitively would split `Labs` from `labs`), empties dropped, duplicates
/// dropped with the first occurrence kept.
pub fn normalize<I, S>(tags: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let t = t.as_ref().trim().to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// The first value of facet `key`, if any tag carries one.
pub fn facet<'a>(tags: &'a [String], key: &str) -> Option<&'a str> {
    tags.iter().find_map(|t| match parse(t) {
        Tag::Facet { key: k, value } if k == key => Some(value),
        _ => None,
    })
}

/// ⭐ **The category value the chips fold** — the `category:` facet first, then
/// the entry's own `category` field (`B-146` §1, §5). The fallback is what keeps
/// every current chip where it is while manifests carry no tags.
pub fn category_of<'a>(tags: &'a [String], category: Option<&'a str>) -> Option<&'a str> {
    facet(tags, CATEGORY).or(category)
}

/// ⭐ **The words a person sees on an app** (`B-257` U4): its category (the
/// facet, else the field) and every bare word, in that order, each once. Other
/// facets are not shown — `maturity:` is its own mark, and an unknown axis is a
/// publisher's machinery, not a word.
pub fn shown_tags<'a>(tags: &'a [String], category: Option<&'a str>) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = Vec::new();
    if let Some(c) = category_of(tags, category) {
        out.push(c);
    }
    for t in tags {
        if let Tag::Word(w) = parse(t) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out
}

/// The convention's reserved axis. Anything but `labs` / `debug` — including
/// no `maturity:` tag at all — is [`Maturity::Stable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maturity {
    Stable,
    /// Marked on the card; listed.
    Labs,
    /// Marked on the card; **left out of the default view**.
    Debug,
}

impl Maturity {
    /// The i18n key of the card's marker, `None` for a stable app.
    pub fn marker_key(self) -> Option<&'static str> {
        match self {
            Self::Stable => None,
            Self::Labs => Some("apps.maturity.labs"),
            Self::Debug => Some("apps.maturity.debug"),
        }
    }

    /// The stable word, for a `data-` attribute a gate reads.
    pub fn word(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Labs => "labs",
            Self::Debug => "debug",
        }
    }
}

/// An app's maturity. ⚠ **`debug` wins over `labs`** when a list carries both:
/// the one that hides an app is the one that must not be lost to tag order.
pub fn maturity(tags: &[String]) -> Maturity {
    let mut out = Maturity::Stable;
    for t in tags {
        if let Tag::Facet { key: MATURITY, value } = parse(t) {
            match value {
                "debug" => return Maturity::Debug,
                "labs" => out = Maturity::Labs,
                _ => {}
            }
        }
    }
    out
}

/// Whether the default view lists an app with these tags.
#[cfg(test)]
pub fn listed_by_default(tags: &[String]) -> bool {
    maturity(tags) != Maturity::Debug
}

/// ⭐ **The search box's test** (`B-146` §6): a case-insensitive substring over
/// name, description and every tag's whole text. An empty (or all-blank) query
/// matches everything. Local and linear — no index, by design.
pub fn matches_search(query: &str, name: &str, description: &str, tags: &[String]) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    name.to_lowercase().contains(&q)
        || description.to_lowercase().contains(&q)
        || tags.iter().any(|t| t.to_lowercase().contains(&q))
}

/// What the Apps window's default view and its search box leave of a list,
/// per item, in the list's own order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Narrowing {
    /// Listed at all: not `maturity:debug`, unless debug apps were asked for.
    /// The chip row is built off these, so typing does not reshape it.
    pub listed: Vec<bool>,
    /// Listed **and** matching the search — what the grid draws and the chips
    /// count.
    pub matches: Vec<bool>,
    /// How many items are `maturity:debug` — the toggle's count, whether or not
    /// it is on.
    pub debug: usize,
}

/// ⭐ **The default view and the search, over one list** (`B-146` §5–§6).
/// Items are `(name, description, tags)`. Pure, so the decision of *which apps
/// are shown* is where `make test` reaches it.
pub fn narrow<'a, I>(items: I, query: &str, show_debug: bool) -> Narrowing
where
    I: IntoIterator<Item = (&'a str, &'a str, &'a [String])>,
{
    let mut out = Narrowing { listed: Vec::new(), matches: Vec::new(), debug: 0 };
    for (name, description, tags) in items {
        let debug = maturity(tags) == Maturity::Debug;
        out.debug += usize::from(debug);
        let listed = show_debug || !debug;
        out.listed.push(listed);
        out.matches.push(listed && matches_search(query, name, description, tags));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_key_value_tag_is_a_facet_and_anything_else_is_a_word() {
        assert_eq!(parse("category:games"), Tag::Facet { key: "category", value: "games" });
        assert_eq!(parse("puzzle"), Tag::Word("puzzle"));
        // First colon splits; the value may carry one.
        assert_eq!(parse("x:a:b"), Tag::Facet { key: "x", value: "a:b" });
        // An empty half names no axis.
        assert_eq!(parse(":games"), Tag::Word(":games"));
        assert_eq!(parse("category:"), Tag::Word("category:"));
    }

    #[test]
    fn normalize_lowercases_trims_and_dedupes_in_first_seen_order() {
        assert_eq!(
            normalize([" Maturity:Labs", "puzzle", "", "PUZZLE", "maturity:labs"]),
            tags(&["maturity:labs", "puzzle"])
        );
    }

    /// ⭐ The fallback that keeps every chip where it is: an entry with no tags
    /// reads its `category` field as `category:{value}` would.
    #[test]
    fn the_category_facet_wins_and_the_field_is_the_fallback() {
        assert_eq!(category_of(&[], Some("audio")), Some("audio"));
        assert_eq!(category_of(&tags(&["category:games"]), Some("audio")), Some("games"));
        assert_eq!(category_of(&tags(&["puzzle", "maturity:labs"]), Some("art")), Some("art"));
        assert_eq!(category_of(&tags(&["category:music"]), None), Some("music"));
        assert_eq!(category_of(&[], None), None);
    }

    #[test]
    fn the_shown_words_are_the_category_then_each_bare_word_once_and_no_other_facet() {
        let t = tags(&["category:games", "maturity:labs", "puzzle", "games", "net:any", "8bit"]);
        assert_eq!(shown_tags(&t, Some("ignored")), vec!["games", "puzzle", "8bit"]);
        let none = tags(&["puzzle"]);
        assert_eq!(shown_tags(&none, Some("cards")), vec!["cards", "puzzle"], "the field when no facet");
        assert!(shown_tags(&[], None).is_empty());
    }

    #[test]
    fn maturity_reads_the_reserved_axis_and_debug_wins() {
        assert_eq!(maturity(&[]), Maturity::Stable);
        assert_eq!(maturity(&tags(&["maturity:labs"])), Maturity::Labs);
        assert_eq!(maturity(&tags(&["maturity:labs", "maturity:debug"])), Maturity::Debug);
        assert_eq!(maturity(&tags(&["maturity:debug", "maturity:labs"])), Maturity::Debug);
        // A value the convention has not given us, and a bare word, are stable.
        assert_eq!(maturity(&tags(&["maturity:beta", "debug"])), Maturity::Stable);
        assert!(!listed_by_default(&tags(&["maturity:debug"])));
        assert!(listed_by_default(&tags(&["maturity:labs"])));
    }

    /// An unknown facet key is no facet this host acts on — and is still found
    /// by the search box.
    #[test]
    fn an_unknown_facet_is_ignored_as_a_facet_and_still_searched() {
        let t = tags(&["audience:kids"]);
        assert_eq!(category_of(&t, None), None);
        assert_eq!(maturity(&t), Maturity::Stable);
        assert!(matches_search("kids", "Chess", "", &t));
        assert!(matches_search("audience:", "Chess", "", &t));
    }

    #[test]
    fn search_is_a_case_insensitive_substring_over_name_description_and_tags() {
        let t = tags(&["category:games", "cards"]);
        assert!(matches_search("", "Solitaire", "", &t));
        assert!(matches_search("   ", "Solitaire", "", &t));
        assert!(matches_search("SOLI", "Solitaire", "", &t));
        assert!(matches_search("patience", "Solitaire", "A game of Patience", &t));
        assert!(matches_search("card", "Solitaire", "", &t));
        assert!(matches_search(" games ", "Solitaire", "", &t));
        assert!(!matches_search("chess", "Solitaire", "A game of Patience", &t));
    }

    /// ⭐ `maturity:debug` is out of the default view, counted for the toggle,
    /// and listed when the toggle asks. Falsified by dropping the `!debug`
    /// term in [`narrow`]: `listed[1]` turns true and the first assert fails.
    #[test]
    fn a_debug_app_is_left_out_of_the_default_view_and_listed_on_request() {
        let none: Vec<String> = Vec::new();
        let debug = tags(&["maturity:debug"]);
        let labs = tags(&["maturity:labs"]);
        let items = || {
            [
                ("Chess", "", none.as_slice()),
                ("Probe", "a debug tool", debug.as_slice()),
                ("Synth", "", labs.as_slice()),
            ]
        };
        let n = narrow(items(), "", false);
        assert_eq!(n.listed, vec![true, false, true], "debug is hidden by default; labs is not");
        assert_eq!(n.matches, n.listed, "an empty search matches every listed app");
        assert_eq!(n.debug, 1);
        let shown = narrow(items(), "", true);
        assert_eq!(shown.listed, vec![true, true, true]);
        assert_eq!(shown.debug, 1, "the count does not depend on the toggle");
        // The search never reaches past the default view: a hidden debug app
        // does not match even when its own words are typed.
        assert_eq!(narrow(items(), "probe", false).matches, vec![false, false, false]);
        assert_eq!(narrow(items(), "probe", true).matches, vec![false, true, false]);
    }
}
