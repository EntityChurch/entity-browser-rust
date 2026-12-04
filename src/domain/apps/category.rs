//! Coarse launcher categories — the filter chips over the merged app catalog.
//!
//! The published catalog carries a **fine** per-entry label
//! ([`super::format::AppEntry::category`] — `cards`, `strategy`, `audio`,
//! `utility`, …: eleven of them in the shipped corpus, measured 2026-09-21
//! across 36 entries) plus the **set** an entry
//! was ingested into (`games` / `apps`, decided by
//! [`super::paths::set_for_type`]). Neither is what a person wants to see as a
//! row of filter buttons: ten chips is a taxonomy, not a filter, and `utility`
//! / `productivity` are publisher words.
//!
//! So there are two levels, and this module owns the fold from one to the
//! other:
//!
//! | coarse chip | fed by |
//! |---|---|
//! | `games`  | the whole `games` **set**, whatever its fine category |
//! | `music`  | fine `audio`, `music` |
//! | `art`    | fine `art` |
//! | `tools`  | fine `utility`, `productivity` |
//! | `media`  | fine `media` |
//! | `developer` | fine `developer` |
//! | `vm_apps` | fine `virtual-machine` — rendered "VM-Apps" |
//! | `other`  | anything else, including an entry with no category at all |
//!
//! ⭐ **`media` and `developer` were added 2026-11-06 (`B-100`), and how we
//! learned we needed them is the lesson.** They had been falling into `other`
//! across five of `entity-apps`' 55 releases, and the only detector in the
//! system was **a packet from the publisher asking us about it** — `AP77`: a
//! check keyed on an identifier (this `match`) goes blind when the population
//! moves and prints like a clean run. So the arms are half the fix and
//! [`unmapped_category`] is the other half: the publish path now reports a
//! chip-deciding value the fold does not place, at the one moment the publisher
//! is looking at the output.
//!
//! **Set wins over category for games, deliberately.** A rhythm game published
//! into the `games` set with `category: "music"` is a game — filing it under
//! Music because of its fine label would hide it from the chip a person
//! actually presses to find games. The fine label is not lost: it is what a
//! future *sub*-chip row inside Games would be built from
//! ([`fine_labels_in`]).
//!
//! ⭐ **Membership overlaps, 2026-12-02 (`B-257` §4.4, the operator: *"it should be
//! tags now … some of them may have overlapping categories"*).** An entry sits
//! under its set/category chip **and** under every chip one of its bare-word
//! tags folds to ([`coarse_of`]): a game tagged `music` is under Games *and*
//! Music. That retires the cost *set wins* was paying — the game is never
//! hidden from Games, so the fine label no longer has to be dropped. And a
//! bare word that folds to no chip is a chip of its own ([`TAG_PREFIX`]; every
//! such word since `B-257` U3, when the row became a select) — derived from the population,
//! never a hand list (`AP77`). Presentation only: R12 keys nothing by a tag.
//!
//! **A chip that would show an empty grid is not rendered** ([`chips_for`]).
//! An empty chip is indistinguishable from a broken filter — you press Music,
//! get nothing, and cannot tell whether the deployment has no music apps or the
//! filter is broken. Counts ride along for the same reason.

use super::paths;

/// The coarse chip an entry belongs to. Stable keys — persisted as the selected
/// filter in window view-state and used as the i18n key stem
/// (`apps.filter.<key>`), so renaming one is a migration, not a relabel.
pub const GAMES: &str = "games";
pub const MUSIC: &str = "music";
pub const ART: &str = "art";
pub const TOOLS: &str = "tools";
pub const MEDIA: &str = "media";
pub const DEVELOPER: &str = "developer";
pub const VM_APPS: &str = "vm_apps";
pub const OTHER: &str = "other";

/// The pseudo-chip meaning "no filter". Never produced by [`coarse_for`] — it
/// is the default selection and the first chip rendered.
pub const ALL: &str = "all";

/// Display order of the coarse chips. `other` is last because it is a
/// remainder, not a category.
pub const COARSE_ORDER: &[&str] =
    &[GAMES, MUSIC, ART, TOOLS, MEDIA, DEVELOPER, VM_APPS, OTHER];

/// A tag chip's key is `tag:<word>` — persisted like a coarse key, and never
/// an i18n stem: the word is the publisher's and is shown as it is.
pub const TAG_PREFIX: &str = "tag:";


/// What the chips read off one entry: its set, its category value (the facet
/// or the field, [`crate::domain::apps::facets::category_of`]) and its tags.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    pub set: &'a str,
    pub category: Option<&'a str>,
    pub tags: &'a [String],
}

impl<'a> From<(&'a str, Option<&'a str>)> for Entry<'a> {
    /// An entry with no tags — how every caller read before `B-257`.
    fn from((set, category): (&'a str, Option<&'a str>)) -> Self {
        Entry { set, category, tags: &[] }
    }
}

/// The bare words of a tag list (facets excluded).
fn words(tags: &[String]) -> impl Iterator<Item = &str> {
    tags.iter().filter_map(|t| match crate::domain::apps::facets::parse(t) {
        crate::domain::apps::facets::Tag::Word(w) => Some(w),
        _ => None,
    })
}

/// ⭐ **The filter key a shown word selects** (`B-257` U5) — the coarse chip
/// it folds to (`game` → Games), else its own `tag:` key. The same fold
/// [`coarse_of`] and [`chips_for`] use, so pressing a word selects the chip
/// that word put the app under.
pub fn key_of_word(word: &str) -> String {
    match coarse_for("", Some(word)) {
        OTHER => format!("{TAG_PREFIX}{word}"),
        coarse => coarse.to_string(),
    }
}

/// ⭐ **Every coarse chip an entry sits under** (`B-257`): its set/category
/// chip, plus each chip a bare-word tag folds to. [`OTHER`] only when nothing
/// else placed it — a remainder, never beside a real chip.
pub fn coarse_of(e: Entry<'_>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let primary = coarse_for(e.set, e.category);
    if primary != OTHER {
        out.push(primary);
    }
    for w in words(e.tags) {
        let k = coarse_for("", Some(w));
        if k != OTHER && !out.contains(&k) {
            out.push(k);
        }
    }
    if out.is_empty() {
        out.push(OTHER);
    }
    out
}

/// Whether an entry is under chip `key` — a coarse key or a `tag:` key.
fn member(key: &str, e: Entry<'_>) -> bool {
    match key.strip_prefix(TAG_PREFIX) {
        Some(word) => words(e.tags).any(|w| w == word),
        None => coarse_of(e).contains(&key),
    }
}

/// The word a `tag:` chip key names, for its label.
pub fn tag_word(key: &str) -> Option<&str> {
    key.strip_prefix(TAG_PREFIX)
}

/// Which coarse chip an entry falls under. See the module table.
///
/// ⚠ **`media` and `developer` are identity arms**, and that is not an
/// accident worth tidying: the publisher's fine vocabulary already uses the
/// coarse word (measured — `category: "media"` on 2 releases, `"developer"` on
/// 3), so the fold maps the word to itself. A reader who expects every arm to
/// rename something will think these are dead.
pub fn coarse_for(set: &str, category: Option<&str>) -> &'static str {
    if set == paths::GAMES_SET {
        return GAMES;
    }
    match category.unwrap_or("") {
        // ⭐ `B-146`: a `category:games` / `category:tools` tag names the coarse
        // chip itself, so the coarse word is an identity arm like `media`.
        // `game` is the bare word the publisher tags games with (`B-257`).
        "games" | "game" => GAMES,
        "audio" | "music" => MUSIC,
        "art" => ART,
        // `word` outside the games set is a reference tool (Dictionary) — meta's
        // `ROUTING-2026-12-01-b-…` §3 found it under Other.
        "utility" | "productivity" | "tools" | "word" => TOOLS,
        "media" => MEDIA,
        "developer" => DEVELOPER,
        "virtual-machine" => VM_APPS,
        _ => OTHER,
    }
}

/// One rendered filter chip: its key and how many entries it would show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    /// A [`COARSE_ORDER`] key, [`ALL`], or `tag:<word>` ([`TAG_PREFIX`]).
    pub key: String,
    pub count: usize,
}

/// The chips to render for a catalog, in [`COARSE_ORDER`] with [`ALL`] first.
///
/// Two suppressions, both so the row can never lie about what pressing it does:
/// a coarse chip with **no** entries is omitted, and when only **one** coarse
/// chip survives the row is dropped entirely (a single chip beside "All" filters
/// nothing — it is chrome claiming to be a control).
///
/// ⚠ **Takes `(set, category)` rather than a catalog entry**, because the fold
/// depends on exactly those two values and they are all §2.4's catalog entry
/// carries ([`crate::domain::apps::launcher`]). Keyed to the deployed `AppEntry` this
/// function would have had to be written twice during the cutover.
pub fn chips_for<'a, I, E>(entries: I) -> Vec<Chip>
where
    I: IntoIterator<Item = E>,
    E: Into<Entry<'a>>,
{
    let entries: Vec<Entry<'a>> = entries.into_iter().map(Into::into).collect();
    let mut counts: Vec<(&'static str, usize)> =
        COARSE_ORDER.iter().map(|k| (*k, 0usize)).collect();
    for e in &entries {
        for key in coarse_of(*e) {
            if let Some(slot) = counts.iter_mut().find(|(k, _)| *k == key) {
                slot.1 += 1;
            }
        }
    }
    let mut present: Vec<Chip> = counts
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(key, count)| Chip { key: key.to_string(), count })
        .collect();
    present.extend(tag_chips(&entries));
    if present.len() < 2 {
        return Vec::new();
    }
    let mut out = vec![Chip {
        key: ALL.to_string(),
        count: entries.len(),
    }];
    out.extend(present);
    out
}

/// The tag chips a population earns: bare words no coarse chip takes, carried
/// by some entries and not by every one (a chip that keeps the whole grid
/// filters nothing), most-carried first, ties in first-seen order.
///
/// ⭐ **Every word, uncapped** (`B-257` U3). The row of boxes this fed was
/// capped at six words carried by four apps; the filter is a select now,
/// which holds sixty words as easily as six, and a tag pressed on a card
/// must be a key the filter knows or the press would show everything.
fn tag_chips(entries: &[Entry<'_>]) -> Vec<Chip> {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for e in entries {
        let mut mine: Vec<&str> = Vec::new();
        for w in words(e.tags) {
            if coarse_for("", Some(w)) != OTHER || mine.contains(&w) {
                continue;
            }
            mine.push(w);
            match seen.iter_mut().find(|(s, _)| *s == w) {
                Some(slot) => slot.1 += 1,
                None => seen.push((w, 1)),
            }
        }
    }
    seen.retain(|(_, n)| *n < entries.len());
    seen.sort_by(|a, b| b.1.cmp(&a.1)); // stable: ties keep first-seen order
    seen.into_iter().map(|(w, count)| Chip { key: format!("{TAG_PREFIX}{w}"), count }).collect()
}

/// ⭐ **Re-count a drawn chip row against what the search leaves** (`B-146`
/// §6). The row's SHAPE comes from [`chips_for`] over the listed population,
/// so it does not reshape under typing and a persisted chip is not silently
/// dropped to *All* mid-word; its COUNTS come from here, so a chip never
/// promises cards the grid then hides (`AP83`). A chip may read 0 while a
/// search is active — that is the honest answer to *Games AND "calc"*.
pub fn recount<'a, I, E>(chips: &mut [Chip], matching: I)
where
    I: IntoIterator<Item = E>,
    E: Into<Entry<'a>>,
{
    for c in chips.iter_mut() {
        c.count = 0;
    }
    for e in matching {
        let e = e.into();
        for c in chips.iter_mut() {
            if c.key == ALL || member(&c.key, e) {
                c.count += 1;
            }
        }
    }
}

/// The selection to render with, given the chips that will actually be drawn.
///
/// [`passes`] degrades an **unknown** key to "show everything"; this covers the
/// case one step to the left — a key that is still in [`COARSE_ORDER`] but has
/// no entries in *this* catalog, so [`chips_for`] omitted its chip. Without
/// this, such a selection filters to an empty grid with no highlighted chip to
/// explain it, which is the same "is the filter broken?" failure the empty-chip
/// suppression exists to prevent.
///
/// Reachable whenever a fine label is promoted out of `other`: adding the
/// `virtual-machine` row emptied `other` in the shipped corpus (measured
/// 2026-09-21 — the three VM entries were all of it), so a profile that had
/// persisted `other` would have reopened the launcher to nothing.
pub fn effective<'a>(chips: &[Chip], selected: &'a str) -> &'a str {
    if selected.is_empty() || selected == ALL {
        return ALL;
    }
    if chips.iter().any(|c| c.key == selected) {
        return selected;
    }
    ALL
}

/// Whether an entry passes the currently-selected chip. [`ALL`] and any
/// unrecognized selection pass everything — a selection persisted before a chip
/// existed (or after one was renamed) must degrade to "show me everything",
/// never to an empty grid the user cannot explain.
#[cfg(test)]
pub fn passes(selected: &str, set: &str, category: Option<&str>) -> bool {
    admits(selected, Entry { set, category, tags: &[] })
}

/// [`passes`], reading the entry's tags too (`B-257`): a coarse chip admits
/// every entry [`coarse_of`] places under it, a `tag:` chip every entry
/// carrying the word. An unknown key still admits everything.
pub fn admits(selected: &str, e: Entry<'_>) -> bool {
    if selected.is_empty() || selected == ALL {
        return true;
    }
    if selected.starts_with(TAG_PREFIX) || COARSE_ORDER.contains(&selected) {
        return member(selected, e);
    }
    true
}

/// ⭐ **The fine `category` value this entry carries that NO coarse chip maps**,
/// or `None` when the fold placed it somewhere it chose.
///
/// This is the detector half of `B-100`, and the defect it answers is that we
/// had **no way to learn a new `category` value had appeared**: `media` and
/// `developer` folded into [`OTHER`] silently across five of `entity-apps`' 55
/// releases, and the only detector in the whole system was a packet from the
/// publisher telling us. That is `AP77` exactly — a check keyed on an
/// identifier (here the hand-written `match` in [`coarse_for`]) goes blind when
/// the population moves and prints like a clean run.
///
/// ⛔ **So it asks [`coarse_for`], it does not mirror it.** A second list of
/// "the values we know" beside the first is the same defect with an extra copy:
/// the arms are the vocabulary, and the only honest question is *"did the fold
/// place this, or did it fall to the remainder."* Adding an arm to
/// [`coarse_for`] silences this function with no edit here.
///
/// **Two deliberate narrowings, because a report that cries wolf is turned off:**
///
/// 1. **An ABSENT or empty category is not reported.** The module table admits
///    *"an entry with no category at all"* as a legitimate [`OTHER`] member, and
///    a publisher cannot act on *"add a chip for nothing."* Absence is not a
///    value, which is the same line [`super::mint::SourceDeclarations::requires`]
///    draws one field over (`[]` means *none*; absent means *unsaid*).
/// 2. **Only where the category DECIDES the chip** — i.e. not the `games` set,
///    where *set wins over category* and a fine label of `holography` still
///    lands under Games. Reporting there would name values that cost nothing.
///
/// ⚠ **What narrowing 2 is blind to, said out loud.** On the §2.4 arm a profile
/// with no deployed catalog for the publisher puts every app in
/// [`paths::APPS_SET`] ([`super::launcher::set_for_release`] rule 2), so a
/// canvas game's `puzzle` DOES decide a chip for a new visitor and lands in
/// `other`. That is a **grouping** defect with its own ask (`A-113`) and the fix
/// is the set, not a `puzzle` chip — so it is deliberately not this report's
/// business. Measured against the real corpus the narrowing costs nothing:
/// every one of the five unmapped-value releases publishes `type: "tool"`.
#[cfg(any(feature = "demo-apps", not(target_arch = "wasm32")))]
pub fn unmapped_category<'a>(set: &str, category: Option<&'a str>) -> Option<&'a str> {
    let c = category.filter(|c| !c.is_empty())?;
    (coarse_for(set, Some(c)) == OTHER).then_some(c)
}

/// Every fine `category` value in a population that no coarse chip maps, with
/// how many entries carry each, in **first-seen** order.
///
/// ⚠ **The distinct VALUES are the actionable unit, not the entries.** The
/// publish report collapses mint notes to a count plus the first one spelled
/// out — correct for 55 copies of one sentence, and it would have hidden
/// precisely this: *"12 notes, first: iptv"* tells a publisher nothing about
/// whether there is one new value or four. What a person does with this is add
/// an arm per value, so the report is per value.
///
/// First-seen rather than sorted: the order is the catalog's own, so the first
/// line of a report names the first app that would have told you.
#[cfg(test)]
pub fn unmapped_in<'a, I>(entries: I) -> Vec<(String, usize)>
where
    I: IntoIterator<Item = (&'a str, Option<&'a str>)>,
{
    let mut out: Vec<(String, usize)> = Vec::new();
    for (set, category) in entries {
        let Some(c) = unmapped_category(set, category) else {
            continue;
        };
        match out.iter_mut().find(|(v, _)| v == c) {
            Some(slot) => slot.1 += 1,
            None => out.push((c.to_string(), 1)),
        }
    }
    out
}

/// The distinct **fine** labels present under one coarse chip, in first-seen
/// order. Not rendered yet — this is the seam a sub-chip row inside Games
/// (`cards` · `strategy` · `puzzle` · …) is built from, kept here so the two
/// levels stay in one module rather than growing a second taxonomy in the view.
#[cfg(test)]
pub fn fine_labels_in<'a, I>(entries: I, coarse: &str) -> Vec<String>
where
    I: IntoIterator<Item = (&'a str, Option<&'a str>)>,
{
    let mut out: Vec<String> = Vec::new();
    for (set, category) in entries {
        if coarse_for(set, category) != coarse {
            continue;
        }
        if let Some(c) = category.filter(|c| !c.is_empty()) {
            if !out.iter().any(|s| s == c) {
                out.push(c.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::apps::format::AppEntry;

    fn entry(id: &str, category: Option<&str>) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: id.to_string(),
            category: category.map(str::to_string),
            ..Default::default()
        }
    }

    /// A deployed entry as the `(set, category)` pair the fold takes — the two
    /// values a §2.4 catalog entry carries too.
    fn cat<'a>(set: &'a str, e: &'a AppEntry) -> (&'a str, Option<&'a str>) {
        (set, e.category.as_deref())
    }

    /// The fold, checked against the eleven fine labels the shipped corpus
    /// actually publishes (re-measured 2026-09-21 across 36 apps; was ten
    /// across 33 on 2026-08-19) rather than against an invented set — a mapping
    /// table is only worth anything if its left column is real.
    ///
    /// ⚠ That left column is a **hand-typed memory**, not a measurement: the
    /// corpus lives in `entity-apps/dist/index.json`, another repo, so nothing
    /// connects this list to what is actually published. The catalog has now
    /// moved under it **three** times (`developer`, `virtual-machine`, `media`)
    /// with this test green every time — which is `AP77` and is what
    /// [`unmapped_category`] exists to stop. ⇒ **the durable fix is the publish
    /// path's report, not a test here.** What landed beside it is a dated
    /// snapshot of the whole measured population
    /// ([`the_fold_places_every_value_the_real_corpus_publishes`]), which is a
    /// regression gate and still not a detector.
    #[test]
    fn the_shipped_corpus_folds_into_the_coarse_chips() {
        // games set — every fine label there lands under Games.
        for c in ["cards", "strategy", "puzzle", "arcade", "word"] {
            assert_eq!(coarse_for(paths::GAMES_SET, Some(c)), GAMES, "games/{c}");
        }
        // apps set — the fine labels the corpus uses.
        assert_eq!(coarse_for(paths::APPS_SET, Some("audio")), MUSIC);
        assert_eq!(coarse_for(paths::APPS_SET, Some("music")), MUSIC);
        assert_eq!(coarse_for(paths::APPS_SET, Some("art")), ART);
        assert_eq!(coarse_for(paths::APPS_SET, Some("utility")), TOOLS);
        assert_eq!(coarse_for(paths::APPS_SET, Some("productivity")), TOOLS);
        assert_eq!(coarse_for(paths::APPS_SET, Some("word")), TOOLS, "Dictionary");
        assert_eq!(coarse_for(paths::APPS_SET, Some("media")), MEDIA);
        assert_eq!(coarse_for(paths::APPS_SET, Some("developer")), DEVELOPER);
        assert_eq!(coarse_for(paths::APPS_SET, Some("virtual-machine")), VM_APPS);
    }

    /// The three VM entries publish `type: "tool"`, so they arrive in the apps
    /// set and are folded by their fine label alone. Pinned with the real ids
    /// because "it lands under VMs" is a claim about the shipped catalog, not
    /// about the match arm.
    #[test]
    fn the_published_virtual_machines_land_under_their_own_chip() {
        for id in ["alpine", "kolibri", "tinycore"] {
            let e = entry(id, Some("virtual-machine"));
            assert_eq!(
                coarse_for(paths::APPS_SET, e.category.as_deref()),
                VM_APPS,
                "{id} must not fall to the catch-all"
            );
            assert!(passes(VM_APPS, paths::APPS_SET, e.category.as_deref()));
            assert!(passes(ALL, paths::APPS_SET, e.category.as_deref()));
            assert!(!passes(OTHER, paths::APPS_SET, e.category.as_deref()));
        }
    }

    /// A selection whose chip is not rendered shows everything. Promoting a
    /// fine label out of `other` empties it — which is exactly what the
    /// `virtual-machine` row did to the shipped corpus — and a persisted
    /// `other` must not become an unexplainable empty grid.
    #[test]
    fn a_selection_with_no_chip_degrades_to_showing_everything() {
        let vm = entry("alpine", Some("virtual-machine"));
        let tool = entry("notes", Some("utility"));
        let chips = chips_for([cat(paths::APPS_SET, &vm), cat(paths::APPS_SET, &tool)]);
        assert!(
            !chips.iter().any(|c| c.key == OTHER),
            "nothing feeds `other` here, so its chip is not drawn"
        );
        assert_eq!(effective(&chips, OTHER), ALL, "stale `other` shows all");
        assert_eq!(effective(&chips, VM_APPS), VM_APPS, "a drawn chip is kept");
        assert_eq!(effective(&chips, ""), ALL);
        assert_eq!(effective(&chips, ALL), ALL);
        // And with no chip row at all, every selection resolves to `all`.
        assert_eq!(effective(&[], VM_APPS), ALL);
    }

    /// A game keeps its chip whatever its fine label says. This is the rule the
    /// module doc calls deliberate; without it a publisher's `category:"music"`
    /// on a rhythm game would move it out of Games.
    #[test]
    fn the_set_decides_a_game_not_its_fine_label() {
        assert_eq!(coarse_for(paths::GAMES_SET, Some("music")), GAMES);
        assert_eq!(coarse_for(paths::GAMES_SET, Some("art")), GAMES);
        assert_eq!(coarse_for(paths::GAMES_SET, None), GAMES);
    }

    /// An app with an unknown or absent category is filed, not dropped — it
    /// still appears under All, and under Other rather than silently nowhere.
    #[test]
    fn an_unknown_category_lands_in_other_never_nowhere() {
        assert_eq!(coarse_for(paths::APPS_SET, Some("holography")), OTHER);
        assert_eq!(coarse_for(paths::APPS_SET, None), OTHER);
        let e = entry("x", Some("holography"));
        let chips = chips_for([cat(paths::APPS_SET, &e), cat(paths::GAMES_SET, &e)]);
        assert!(chips.iter().any(|c| c.key == OTHER && c.count == 1));
        assert!(passes(ALL, paths::APPS_SET, Some("holography")));
        assert!(passes(OTHER, paths::APPS_SET, Some("holography")));
    }

    /// A chip whose grid would be empty must not render — pressing it would be
    /// indistinguishable from a broken filter.
    #[test]
    fn an_empty_chip_is_not_rendered_and_counts_are_real() {
        let cards = entry("war", Some("cards"));
        let synth = entry("synth", Some("audio"));
        let radio = entry("radio", Some("audio"));
        let chips = chips_for([
            cat(paths::GAMES_SET, &cards),
            cat(paths::APPS_SET, &synth),
            cat(paths::APPS_SET, &radio),
        ]);
        let keys: Vec<&str> = chips.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, vec![ALL, GAMES, MUSIC], "art/tools/other are empty");
        assert_eq!(chips[0].count, 3, "All counts every entry");
        assert_eq!(chips[1].count, 1);
        assert_eq!(chips[2].count, 2);
    }

    /// One surviving chip means there is nothing to filter, so the row is
    /// dropped whole rather than rendering "All · Games" — two buttons that
    /// show the same grid.
    #[test]
    fn a_single_category_renders_no_chip_row_at_all() {
        let a = entry("war", Some("cards"));
        let b = entry("chess", Some("strategy"));
        assert!(chips_for([cat(paths::GAMES_SET, &a), cat(paths::GAMES_SET, &b)]).is_empty());
        assert!(chips_for(std::iter::empty::<Entry<'_>>()).is_empty());
    }

    /// A stale or unknown persisted selection shows everything. The failure it
    /// prevents is a user reopening the launcher to an empty grid after a chip
    /// key changed, with no way to work out why.
    #[test]
    fn an_unknown_selection_degrades_to_showing_everything() {
        assert!(passes("retro-arcade", paths::APPS_SET, Some("audio")));
        assert!(passes("", paths::GAMES_SET, Some("cards")));
        assert!(!passes(MUSIC, paths::GAMES_SET, Some("cards")));
    }

    /// ⭐⭐ **The detector, against the population that defeated us** — the
    /// `(type, category)` pairs `entity-apps` actually publishes, measured
    /// 2026-11-06 over all 55 entries of their `dist/index.json` at their tip
    /// `ad14835f5`, not typed from memory and not sampled.
    ///
    /// The whole measured population, with counts:
    ///
    /// | `type` | `category` | n |
    /// |---|---|---|
    /// | `calendar` | `productivity` | 1 |
    /// | `canvas-game` | `arcade` · `cards` · `puzzle` · `strategy` · `word` | 2·4·5·4·2 |
    /// | `tool` | `art` · `audio` · `music` · `productivity` · `utility` · `virtual-machine` | 5·7·1·8·8·3 |
    /// | `tool` | ⛔ **`developer`** | 3 |
    /// | `tool` | ⛔ **`media`** | 2 |
    ///
    /// ⚠ **And it corrects `B-100`'s own row, which conflated two things.** The
    /// row reads *"`media` (`iptv`, `player`) and `developer` (`code-editor`,
    /// `runner`, `iade`)"* as though those five were category values; they are
    /// the app **ids**. The unmapped values are exactly **two** — `media` and
    /// `developer` — which is why the fold needs two arms rather than five.
    ///
    /// ⛔⛔ **What this test is, and what it is NOT.** It is a **dated snapshot**
    /// of another repo's population, typed into our tree, asserting that the
    /// fold as it stands today places every value in it. That makes it a
    /// regression gate — pull the `media` arm and it reds — and it is the
    /// falsification record: before the two arms landed this same list produced
    /// `[("developer", 3), ("media", 2)]`, verified by removing them.
    ///
    /// ⚠ It is **not** a detector. A snapshot cannot see a value they add
    /// tomorrow, and a mirrored list is the stale comparand that caused the
    /// problem in the first place (`D24`, and `entity-apps`' own mirror of it:
    /// their test held a stale copy of our CSP floor). The live detector is the
    /// publish path, where the population is actually readable.
    ///
    /// **Re-measured 2026-12-02** (68 releases): the one new unmapped pair was
    /// `("tool", "word")`, Dictionary, folding to Other — meta found it first.
    #[test]
    fn the_fold_places_every_value_the_real_corpus_publishes() {
        // One row per measured (type, category) pair, folded through the real
        // `set_for_type` rather than an assumed set — the pair is what their
        // index carries and the set is ours to derive.
        let corpus: &[(&str, &str, usize)] = &[
            ("calendar", "productivity", 1),
            ("canvas-game", "arcade", 2),
            ("canvas-game", "cards", 4),
            ("canvas-game", "puzzle", 5),
            ("canvas-game", "strategy", 4),
            ("canvas-game", "word", 4),
            ("tool", "art", 5),
            ("tool", "audio", 7),
            ("tool", "developer", 6),
            ("tool", "media", 2),
            ("tool", "music", 1),
            ("tool", "productivity", 9),
            ("tool", "utility", 9),
            ("tool", "virtual-machine", 8),
            // Dictionary: a `word` TOOL, which folded to Other until 12-02.
            ("tool", "word", 1),
        ];
        let entries: Vec<(&str, Option<&str>)> = corpus
            .iter()
            .flat_map(|(ty, cat, n)| {
                std::iter::repeat_n((paths::set_for_type(ty), Some(*cat)), *n)
            })
            .collect();
        assert_eq!(entries.len(), 68, "the measured corpus is 68 releases (entity-apps `dist/index.json`, 12-02)");

        assert_eq!(
            unmapped_in(entries.iter().copied()),
            Vec::new(),
            "every value this corpus publishes now has a chip — pull an arm and this reds"
        );

        // And the two that earned the arms land on them, by the fine value and
        // not by anything derived from the ids.
        assert_eq!(coarse_for(paths::APPS_SET, Some("media")), MEDIA);
        assert_eq!(coarse_for(paths::APPS_SET, Some("developer")), DEVELOPER);

        // The chip row this corpus draws, counts included — the surface claim,
        // which the fold alone does not make (`AP83`: a surface that COUNTS and
        // one that SHOWS must agree).
        let chips = chips_for(entries.iter().copied());
        let drawn: Vec<(&str, usize)> = chips.iter().map(|c| (c.key.as_str(), c.count)).collect();
        assert_eq!(
            drawn,
            vec![
                (ALL, 68),
                (GAMES, 19),
                (MUSIC, 8),
                (ART, 5),
                (TOOLS, 20),
                (MEDIA, 2),
                (DEVELOPER, 6),
                (VM_APPS, 8),
            ],
            "`other` is EMPTY for this corpus, so its chip is not drawn at all"
        );
    }

    /// The two narrowings, each as the case that would make the report lie.
    ///
    /// An absent category is a legitimate `other` member and a publisher cannot
    /// act on it; a `games`-set entry's fine label does not decide its chip, so
    /// naming it would be noise. Both are the difference between a report
    /// somebody reads and one somebody turns off.
    #[test]
    fn the_detector_is_silent_where_a_report_would_be_noise() {
        assert_eq!(unmapped_category(paths::APPS_SET, None), None, "absence is not a value");
        assert_eq!(unmapped_category(paths::APPS_SET, Some("")), None, "nor is empty");
        assert_eq!(
            unmapped_category(paths::GAMES_SET, Some("holography")),
            None,
            "the set decides a game, so its fine label costs nothing"
        );
        // And a mapped value is silent on the arm where it IS the decider.
        for c in ["audio", "music", "art", "utility", "productivity", "virtual-machine"] {
            assert_eq!(unmapped_category(paths::APPS_SET, Some(c)), None, "{c} is mapped");
        }
        // Nothing but the chip-deciding remainder speaks.
        assert_eq!(unmapped_category(paths::APPS_SET, Some("holography")), Some("holography"));
        // An absent category never becomes a row, even mixed in with real ones.
        assert_eq!(
            unmapped_in([
                (paths::APPS_SET, None),
                (paths::APPS_SET, Some("")),
                (paths::GAMES_SET, Some("puzzle")),
                (paths::APPS_SET, Some("holography")),
            ]),
            vec![("holography".to_string(), 1)]
        );
        assert!(unmapped_in(std::iter::empty()).is_empty());
    }

    /// ⛔ **The detector is derived from the fold, not from a second list** —
    /// the property that keeps it from being `AP77` a second time. Adding an arm
    /// to `coarse_for` must silence the report with no edit in the detector, so
    /// the check is: every value the fold places is silent, and the ONLY values
    /// it names are ones `coarse_for` sends to `OTHER`.
    ///
    /// Falsifies the "mirrored list" implementation, which would keep reporting
    /// a value after its arm landed.
    #[test]
    fn the_detector_asks_the_fold_so_a_new_arm_silences_it() {
        for c in ["audio", "music", "art", "utility", "productivity", "virtual-machine", "nope"] {
            let placed = coarse_for(paths::APPS_SET, Some(c));
            assert_eq!(
                unmapped_category(paths::APPS_SET, Some(c)).is_some(),
                placed == OTHER,
                "{c}: reported iff the fold sent it to the remainder"
            );
        }
    }

    /// ⭐⭐ **Every chip key has a label in every locale, and nothing else
    /// checked this.**
    ///
    /// Found while adding `media`/`developer` (`B-100`): the view resolves a
    /// chip's label as `i18n::t(&format!("apps.filter.{}", chip.key))`
    /// (`dom::games::controls_row`) — a **computed** key, and
    /// `i18n-callsite-check` reads *literal* call sites only (953 of them). So
    /// the one contract between this module's roster and the string catalog had
    /// no enforcement point anywhere: `t()` renders a missing key as the key
    /// itself, which means a new chip with no string ships a chip reading
    /// **"media"** in all 30 locales, with `make lint` and `make test` green.
    ///
    /// ⚠ Keyed on [`COARSE_ORDER`] + [`ALL`] — the **roster**, derived — not on
    /// a list of keys typed here, which would be the same blindness one file
    /// over (`AP77`).
    ///
    /// ⛔⛔ **Scope, and it is narrower than the first version of this test
    /// claimed.** It asserts the key is in the **EN base**, and nothing more.
    /// The first draft looped [`crate::i18n::available_locales`] asserting
    /// `catalog_has(&loc.id, …)` per locale — and that loop asserted *nothing*,
    /// because [`crate::i18n::catalog_has`] falls through to the EN map when the
    /// overlay has no entry, so a locale **missing** the key still answers
    /// `true`. Caught by deleting `apps.filter.media` from `ja.json`: this test
    /// stayed green. ⇒ **the 30-locale half belongs to `i18n-locale-check`**,
    /// which reds on exactly that deletion (*"ja: missing 1 key(s) present in
    /// the EN base"*), and duplicating it here as a loop that cannot fail is
    /// worse than not writing it — a check reporting clean while switched off.
    #[test]
    fn every_chip_key_has_a_label_in_the_en_base() {
        let keys: Vec<&str> = COARSE_ORDER.iter().copied().chain([ALL]).collect();
        assert_eq!(keys.len(), 9, "8 coarse chips + `all`");
        for key in &keys {
            let full = format!("apps.filter.{key}");
            assert!(
                crate::i18n::catalog_has("en", &full),
                "{full} is missing from the EN base — the chip would render as {key:?} \
                 in every locale, and no lint can see it: the view's key is a `format!`"
            );
        }
    }

    /// The sub-chip seam: fine labels under a coarse chip, deduped, in
    /// first-seen order, and only for that chip.
    #[test]
    fn fine_labels_are_the_sub_chip_seam() {
        let cards = entry("war", Some("cards"));
        let strat = entry("chess", Some("strategy"));
        let cards2 = entry("solitaire", Some("cards"));
        let audio = entry("radio", Some("audio"));
        let all = [
            cat(paths::GAMES_SET, &cards),
            cat(paths::GAMES_SET, &strat),
            cat(paths::GAMES_SET, &cards2),
            cat(paths::APPS_SET, &audio),
        ];
        assert_eq!(fine_labels_in(all, GAMES), vec!["cards", "strategy"]);
        assert_eq!(fine_labels_in(all, MUSIC), vec!["audio"]);
    }

    /// ⭐ `B-146` §5: a `category:` tag decides the chip, and with no tags the
    /// `category` field reads exactly as it did — so every current chip, and
    /// the chip key a returning profile persisted, stay where they are.
    #[test]
    fn a_category_tag_decides_the_chip_and_the_field_is_the_fallback() {
        use crate::domain::apps::facets::category_of;
        let none: Vec<String> = Vec::new();
        let tagged = vec!["category:games".to_string(), "cards".to_string()];
        // The fallback: untagged entries fold as before.
        assert_eq!(coarse_for(paths::APPS_SET, category_of(&none, Some("audio"))), MUSIC);
        assert_eq!(coarse_for(paths::APPS_SET, category_of(&none, Some("utility"))), TOOLS);
        // The facet wins over the field, and its value may be the coarse word.
        assert_eq!(coarse_for(paths::APPS_SET, category_of(&tagged, Some("utility"))), GAMES);
        let tools = vec!["category:tools".to_string()];
        assert_eq!(coarse_for(paths::APPS_SET, category_of(&tools, None)), TOOLS);
        // A persisted `games` selection passes the tagged entry.
        assert!(passes(GAMES, paths::APPS_SET, category_of(&tagged, None)));
    }

    /// ⭐ `B-146` §6: the row's shape is the listed population's, its counts are
    /// what the search leaves — and a chip AND a search is an intersection.
    #[test]
    fn recount_counts_what_the_search_leaves_without_reshaping_the_row() {
        let listed = [
            (paths::GAMES_SET, Some("cards")),
            (paths::APPS_SET, Some("utility")),
            (paths::APPS_SET, Some("utility")),
        ];
        let mut chips = chips_for(listed);
        assert_eq!(
            chips.iter().map(|c| (c.key.as_str(), c.count)).collect::<Vec<_>>(),
            vec![(ALL, 3), (GAMES, 1), (TOOLS, 2)]
        );
        // The search left one tool.
        recount(&mut chips, [(paths::APPS_SET, Some("utility"))]);
        assert_eq!(
            chips.iter().map(|c| (c.key.as_str(), c.count)).collect::<Vec<_>>(),
            vec![(ALL, 1), (GAMES, 0), (TOOLS, 1)],
            "Games stays in the row, honestly at 0 — Games AND the search is nothing"
        );
        // The selection is still honoured: `effective` resolves against the row.
        assert_eq!(effective(&chips, GAMES), GAMES);
    }

    fn tags(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    /// ⭐ `B-257` §4.4: a game tagged `music` is under Games AND Music, and a
    /// word that folds to nothing adds nothing — `other` stays a remainder.
    #[test]
    fn a_tag_puts_an_entry_under_a_second_chip_and_other_is_only_a_remainder() {
        let rhythm = tags(&["game", "music"]);
        let e = Entry { set: paths::GAMES_SET, category: Some("arcade"), tags: &rhythm };
        assert_eq!(coarse_of(e), vec![GAMES, MUSIC]);
        assert!(admits(GAMES, e) && admits(MUSIC, e) && !admits(TOOLS, e));

        // A tools app tagged `game` (a word game) is a game too.
        let wordgame = tags(&["game", "words"]);
        let w = Entry { set: paths::APPS_SET, category: Some("word"), tags: &wordgame };
        assert_eq!(coarse_of(w), vec![TOOLS, GAMES]);

        // Nothing placed it: Other, and only Other.
        let odd = tags(&["plants"]);
        let o = Entry { set: paths::APPS_SET, category: None, tags: &odd };
        assert_eq!(coarse_of(o), vec![OTHER]);
        // A tag that folds lifts an uncategorised entry OUT of Other.
        let m = tags(&["music"]);
        assert_eq!(coarse_of(Entry { set: paths::APPS_SET, category: None, tags: &m }), vec![MUSIC]);
    }

    /// Every bare word is a chip, never when every entry carries it, never
    /// when a coarse chip already takes it; counts overlap honestly (`AP83`),
    /// most-carried first, uncapped (`B-257` U3).
    #[test]
    fn tag_chips_are_derived_from_the_population_and_filter_what_they_count() {
        let linux = tags(&["linux", "os"]);
        let only_linux = tags(&["linux"]);
        let game = tags(&["game", "linux"]);
        let none: Vec<String> = Vec::new();
        let entries = [
            Entry { set: paths::APPS_SET, category: Some("virtual-machine"), tags: &linux },
            Entry { set: paths::APPS_SET, category: Some("virtual-machine"), tags: &linux },
            Entry { set: paths::APPS_SET, category: Some("developer"), tags: &only_linux },
            Entry { set: paths::GAMES_SET, category: Some("cards"), tags: &game },
            Entry { set: paths::APPS_SET, category: Some("utility"), tags: &none },
        ];
        let chips = chips_for(entries);
        let drawn: Vec<(&str, usize)> = chips.iter().map(|c| (c.key.as_str(), c.count)).collect();
        assert_eq!(
            drawn,
            vec![(ALL, 5), (GAMES, 1), (TOOLS, 1), (DEVELOPER, 1), (VM_APPS, 2), ("tag:linux", 4), ("tag:os", 2)],
            "every word earns a chip, most-carried first; `game` folds to Games"
        );
        // The tag chip shows exactly what it counted, across coarse chips.
        let shown = entries.iter().filter(|e| admits("tag:linux", **e)).count();
        assert_eq!(shown, 4);
        assert_eq!(tag_word("tag:linux"), Some("linux"));
        assert_eq!(effective(&chips, "tag:linux"), "tag:linux");
        // A tag chip the population does not carry degrades to All.
        assert_eq!(effective(&chips, "tag:absent"), ALL);

        // A word every entry carries filters nothing, so it is not a chip.
        let all_linux = [
            Entry { set: paths::APPS_SET, category: Some("utility"), tags: &only_linux },
            Entry { set: paths::APPS_SET, category: Some("utility"), tags: &only_linux },
            Entry { set: paths::APPS_SET, category: Some("utility"), tags: &only_linux },
            Entry { set: paths::APPS_SET, category: Some("utility"), tags: &only_linux },
            Entry { set: paths::GAMES_SET, category: None, tags: &only_linux },
        ];
        assert!(!chips_for(all_linux).iter().any(|c| c.key == "tag:linux"));

        // Uncapped: eight words, eight chips — and a word on ONE app is one.
        let many = tags(&["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8"]);
        let pop = vec![
            Entry { set: paths::APPS_SET, category: None, tags: &none },
            Entry { set: paths::APPS_SET, category: None, tags: &many },
        ];
        let n = chips_for(pop).iter().filter(|c| c.key.starts_with(TAG_PREFIX)).count();
        assert_eq!(n, 8);
    }

    /// A pressed word selects the chip it put the app under: a word that
    /// folds to a shelf selects the shelf, any other word its own tag chip.
    #[test]
    fn a_pressed_word_selects_the_chip_it_put_the_app_under() {
        assert_eq!(key_of_word("game"), GAMES);
        assert_eq!(key_of_word("linux"), "tag:linux");
        let l = tags(&["linux", "game"]);
        let e = Entry { set: paths::APPS_SET, category: None, tags: &l };
        assert!(admits(&key_of_word("linux"), e));
        assert!(admits(&key_of_word("game"), e));
    }

    /// A recount reads tags too, so a tag chip's count is what the search
    /// leaves (`B-146` §6 carried to `B-257`).
    #[test]
    fn recount_counts_tag_chips_against_the_search() {
        let l = tags(&["linux"]);
        let entries: Vec<Entry<'_>> =
            (0..4).map(|_| Entry { set: paths::APPS_SET, category: Some("utility"), tags: &l }).collect();
        let mut with_game = entries.clone();
        with_game.push(Entry { set: paths::GAMES_SET, category: None, tags: &[] });
        let mut chips = chips_for(with_game.iter().copied());
        recount(&mut chips, entries.iter().take(1).copied());
        let tag = chips.iter().find(|c| c.key == "tag:linux").expect("the tag chip is drawn");
        assert_eq!(tag.count, 1);
    }
}
