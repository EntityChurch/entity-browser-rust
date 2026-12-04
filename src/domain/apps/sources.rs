//! **Whose apps a surface is reading** — the pure half of the route/holdings
//! split (`B-79`, `DESIGN-2026-11-05-b` §6).
//!
//! ## ⛔ The finding this module is the answer to
//!
//! Until this existed, *"which publishers' apps are mine to show"* was
//! `list_origins(peers, me)` minus my own peer and **nothing else** — so an
//! origin registered by **pressing one button after resolving one name**
//! (`views::registry_browser::model::register_route`, which writes
//! [`SOURCE_USER`](crate::domain::content_site::origins::SOURCE_USER)) was read exactly
//! like an origin the **deployer** declared. One resolve, one press, and a
//! stranger's entire app catalog was in somebody's launcher permanently, with
//! nothing saying so and no way to take it out.
//!
//! The registration is not the defect — `register_route`'s own doc has the
//! model right: *"registering an origin says WHERE a peer is; it does not say
//! WHAT it hosts."* The defect was one consumer reading the first as the
//! second.
//!
//! ## The two paths, and **both are legitimate**
//!
//! | path | who decided | what this module answers |
//! |---|---|---|
//! | the **deployment** registered N publishers | the deployer | [`AppScope::Estate`] — list all of them, which is the whole point of a curated estate (`B-76`) |
//! | a **person** resolved a name and went looking | the end user | [`AppScope::Publisher`] — show **that** publisher, and nothing is taken |
//!
//! ⛔ **Do not "fix" the first path by making it ask permission.** A deployer
//! who registered an origin *has* decided; asking the visitor to re-decide is
//! the kiosk asking permission to be a kiosk.
//!
//! ## What a scope is NOT
//!
//! It is not a holdings record. Browsing writes nothing, and **taking** an app
//! is a second act — `PROPOSAL-APP-CONVENTION-APPLICATION` §2.5's adoption
//! record, which is unbuilt. Until it exists, *"what do I have"* is still
//! recomputed from the estate per render, and this module narrows that claim to
//! the one party who made it rather than making it true.
//!
//! ⚠ **Pure, and takes rows rather than a `Peers`**, for this crate's usual
//! reason: every arm of the decision is then reachable from `make test` on the
//! native target, including the ones a browser would have to be pointed at a
//! four-publisher federation to produce (`AP79`).

use crate::domain::content_site::origins::SOURCE_USER;

/// What an apps surface is looking at.
///
/// ⭐ **Two arms, because the question *"whose apps are these"* has two honest
/// answers and a `&str` would have collapsed them** — the empty string meaning
/// *the estate* is exactly the AP40 shape (one value doing duty for two facts),
/// and the persisted view-state spells it that way precisely because a stored
/// field has to. The decode is the one place that becomes a scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppScope {
    /// **This profile's own estate**: this profile's own tree, plus every
    /// publisher the *deployment* registered.
    Estate,
    /// **One publisher, being browsed.** Whatever put their address in the
    /// registry, a scope aimed at them shows their catalog and nothing else.
    Publisher(String),
    /// ⭐ **Search the registry** (`B-257` chunk 3): every publisher the walk
    /// of the pinned registry found carrying apps
    /// ([`crate::domain::apps::registry_walk`]). Looking adds nothing to the
    /// person's list (`B-79`); opening an app does, alone.
    Registry,
}

/// The persisted subject that means [`AppScope::Registry`]. ⚠ **Never a peer
/// id** — a peer id has no colon — so it cannot collide with
/// [`AppScope::Publisher`]. An older build reads it as a publisher it cannot
/// find, and shows an empty browse with its way back.
pub const REGISTRY_SUBJECT: &str = ":registry"; // i18n-ignore — a stored token

impl AppScope {
    /// Read a scope off a persisted field: the empty string is the estate.
    ///
    /// ⚠ Trimmed, because a view-state is a stored string and `" "` is not a
    /// peer id. A whitespace subject would otherwise build a source row for a
    /// publisher whose catalog path is `/ /app/application/catalog`.
    pub fn from_subject(subject: &str) -> Self {
        let subject = subject.trim();
        if subject.is_empty() {
            Self::Estate
        } else if subject == REGISTRY_SUBJECT {
            Self::Registry
        } else {
            Self::Publisher(subject.to_string())
        }
    }

    /// The field form — the inverse of [`Self::from_subject`].
    #[cfg(test)]
    pub fn subject(&self) -> &str {
        match self {
            Self::Estate => "",
            Self::Publisher(p) => p,
            Self::Registry => REGISTRY_SUBJECT,
        }
    }

    /// Is this a publisher the person went to look at, rather than their own
    /// list? Read by the surface so the title and the way back can exist.
    pub fn is_browsing(&self) -> bool {
        matches!(self, Self::Publisher(_) | Self::Registry)
    }
}

/// **Which publishers to read, and where each is fetched from.**
///
/// `rows` is [`crate::domain::content_site::origins::list_origins_marked`]'s
/// `(peer, origin, source)` — supersession already resolved, the mark carried
/// with the row (see that function for why it is not looked up per peer).
///
/// Returns `(publisher, Some(origin))` when a fetch is possible, or
/// `(publisher, None)` when it is not — which is not an error and is not a
/// filter:
///
/// - [`AppScope::Estate`] **always** carries `(me, None)` first — this
///   profile's own tree, which is the whole list in the plain `make serve`
///   case and the first row of it everywhere else (see the arm for the defect
///   that earned the word *always*);
/// - for [`AppScope::Publisher`] with **no registered address**, the row is
///   `(them, None)`. ⭐ **Deliberately a row and not an omission:** a catalog
///   cached on an earlier visit is still in the store at their paths (core
///   §1.4) and still renders, and dropping the row would answer *"this
///   publisher has no apps"* about a publisher whose apps are on disk. Nothing
///   is fetched — `refresh_catalogs` skips a row with no origin — so this is
///   *"what I hold, with no way to ask for more"*, said as such.
#[cfg(test)]
pub fn sources_for(
    rows: &[(String, String, String)],
    me: &str,
    scope: &AppScope,
) -> Vec<(String, Option<String>)> {
    sources_for_added(rows, me, scope, &Added::new(), &[])
}

/// The publishers a person **added** to their own list (`crate::domain::apps::added`,
/// §2.6's *sources*) — by peer id.
pub type Added = std::collections::BTreeSet<String>;

/// [`sources_for`], with the publishers the person **added** (§2.6, `B-133`).
///
/// ⭐ **An added publisher is in the estate whatever its route row says** — a
/// `user`-marked address (they looked the name up, then pressed *Add*) is
/// fetched from; a publisher with no row at all is still listed, as
/// `(them, None)`, for the [`AppScope::Publisher`] arm's reason: what is held
/// still renders. ⛔ **Looking a name up still adds nothing** — only the
/// record does, which is `B-79`'s line kept.
///
/// `walked` is the registry walk's publishers
/// ([`crate::domain::apps::registry_walk::sources`]) and is read only by
/// [`AppScope::Registry`]. A caller that never shows that scope passes `&[]`.
pub fn sources_for_added(
    rows: &[(String, String, String)],
    me: &str,
    scope: &AppScope,
    added: &Added,
    walked: &[(String, Option<String>)],
) -> Vec<(String, Option<String>)> {
    match scope {
        // ⭐ Every publisher the walk found carrying apps, at the origin its
        // signed binding gave — or, where the binding carried none, the route
        // this profile already holds. Mine are not repeated: they are on my
        // own list and this scope is the registry's.
        AppScope::Registry => walked
            .iter()
            .filter(|(p, _)| p != me)
            .map(|(p, origin)| {
                let origin = origin.clone().or_else(|| {
                    rows.iter().find(|(peer, _, _)| peer == p).map(|(_, o, _)| o.clone())
                });
                (p.clone(), origin)
            })
            .collect(),
        AppScope::Publisher(them) if them == me => vec![(me.to_string(), None)],
        AppScope::Publisher(them) => {
            let origin = rows
                .iter()
                .find(|(peer, _, _)| peer == them)
                .map(|(_, origin, _)| origin.clone());
            vec![(them.clone(), origin)]
        }
        AppScope::Estate => {
            // ⭐⭐ **This profile's OWN apps are always in its own list** — and
            // until the accounting view existed, they were not.
            //
            // ⛔ The estate used to be *"the registered publishers, and only
            // if there are none, my own tree"*. So the moment a deployment
            // registered anybody, a profile that had published apps of its own
            // stopped seeing them: no card, no chip, no way in. **Measured in a
            // browser** on the local federation, where *where your apps come
            // from* reported *"This profile — here: 5"* over a grid of 17 that
            // contained none of those five. One surface could count them and
            // the other could not show them.
            //
            // ⚠ It costs nothing where it does not apply: a visitor profile
            // publishes nothing, so the row reads an empty catalog, and
            // `refresh_catalogs` never fetches for an `origin: None` row.
            let mut out: Vec<(String, Option<String>)> = vec![(me.to_string(), None)];
            let estate: Vec<(String, Option<String>)> = rows
                .iter()
                // ⛔ The split. A `user`-marked row is an address the person
                // went and got; it is not a publisher the deployer put in this
                // profile's estate. Same line `withdrawn_rows` draws from the
                // other direction (*"a `user`-marked row is never withdrawn …
                // which no deployment document has any claim over"*).
                //
                // ⚠ An **unmarked** legacy row decodes as
                // `SOURCE_DEPLOYMENT` (`origins::decode_source`), so it stays
                // in the estate. That is the direction to be wrong in: the
                // marks were added after those rows were written, and every
                // one of them was written by a deployment adopt.
                .filter(|(peer, _, source)| source != SOURCE_USER || added.contains(peer))
                .filter(|(peer, _, _)| peer != me)
                .map(|(peer, origin, _)| (peer.clone(), Some(origin.clone())))
                .collect();
            // Mine first: a person's own apps are the ones they are least
            // surprised to see at the top, and the old fallback made this the
            // whole list anyway.
            out.extend(estate);
            // Added with no address at all: what is held still renders.
            for peer in added {
                if peer != me && !out.iter().any(|(p, _)| p == peer) {
                    out.push((peer.clone(), None));
                }
            }
            out
        }
    }
}

/// **How a publisher got into this profile's reach** — `DESIGN-2026-11-05-b`
/// §3's **fact 4**, *"how did this get here"*, which that reading found had
/// **no field anywhere**.
///
/// ⭐ It is derivable today only because [`SOURCE_USER`] vs `SOURCE_DEPLOYMENT`
/// already distinguishes the two writers; `B-79` made one consumer honour the
/// mark, and this makes it **sayable**. ⚠ That is still not a holdings record:
/// it says who put the *address* here, not that anything was taken. §2.5's
/// adoption record (`B-81`) is the one that answers *what did I take*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRoute {
    /// This profile's own tree — we are the publisher.
    Mine,
    /// The **deployer** registered this publisher. A curated estate, which is
    /// the whole point of a kiosk (`B-76`) and is nobody's mistake.
    Deployment,
    /// The **person** went and got this address — a name they resolved, which
    /// `register_route` wrote as a routing fact. ⛔ It does **not** put their
    /// apps in this profile's list, and that split is `B-79`.
    Person,
    /// ⭐ **The person ADDED this publisher to their list** (`B-133`, §2.6's
    /// *source*) — a record they wrote by pressing *Add*, not an address they
    /// happened to look up. Decided before [`Self::Person`] and [`Self::NoRoute`],
    /// never before [`Self::Deployment`]: a publisher the site already carries
    /// is the site's, and adding it changes nothing.
    Added,
    /// No registered address at all: a catalog cached on an earlier visit whose
    /// origin row is gone. ⚠ Not an error — `sources_for`'s own
    /// `(them, None)` row renders exactly this case.
    NoRoute,
}

impl AppRoute {
    /// A stable word per arm, for a diagnostic attribute and a gate — the job
    /// [`PublisherLine::word`] does one fact over.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Mine => "mine",             // i18n-ignore — a diagnostic key
            Self::Deployment => "deployment", // i18n-ignore
            Self::Person => "person",         // i18n-ignore
            Self::Added => "added",           // i18n-ignore
            Self::NoRoute => "no-route",      // i18n-ignore
        }
    }

    /// The sentence a person reads. Composed here for
    /// [`PublisherLine::text`]'s reason: a sentence in the wasm-only renderer
    /// is a sentence no gate reads (`AP79`).
    pub fn text(&self) -> String {
        match self {
            Self::Mine => crate::i18n::t("apps.route_mine", &[]),
            Self::Deployment => crate::i18n::t("apps.route_deployment", &[]),
            Self::Person => crate::i18n::t("apps.route_person", &[]),
            Self::Added => crate::i18n::t("apps.route_added", &[]),
            Self::NoRoute => crate::i18n::t("apps.route_none", &[]),
        }
    }

    /// ⭐ **Do this publisher's apps appear in the person's own list?** The
    /// predicate [`sources_for`]'s `Estate` arm decides with, named so the two
    /// cannot drift — gated by
    /// [`the_route_and_the_estate_are_the_same_decision`](tests).
    #[cfg(test)]
    pub fn in_my_list(&self) -> bool {
        matches!(self, Self::Mine | Self::Deployment | Self::Added)
    }

    /// **Every visitor to this site has this publisher in their list** — the
    /// deployment's route, and only it. What a shared `?open=app:<id>` may rely
    /// on (`B-134`): [`Self::Mine`] and [`Self::Added`] are in *my* list, and a
    /// bare id resolved in somebody else's opens nothing.
    pub fn shared_by_the_site(&self) -> bool {
        matches!(self, Self::Deployment)
    }
}

/// [`AppRoute`] for one publisher, off the same marked rows [`sources_for`]
/// reads.
///
/// ⚠ **`me` wins over a row.** A profile that somehow holds an origin for its
/// own peer is still its own publisher — the question this answers is *who put
/// this publisher in reach*, and for our own tree the answer cannot be anybody
/// else. (That is the opposite order from [`publisher_line`], on purpose and for
/// a different question: there, an origin means *that is where the bytes came
/// from*.)
#[cfg(test)]
pub fn route_for(rows: &[(String, String, String)], me: &str, publisher: &str) -> AppRoute {
    route_for_added(rows, me, publisher, &Added::new())
}

/// [`route_for`], knowing which publishers the person added.
pub fn route_for_added(rows: &[(String, String, String)], me: &str, publisher: &str, added: &Added) -> AppRoute {
    if publisher == me {
        return AppRoute::Mine;
    }
    match rows.iter().find(|(peer, _, _)| peer == publisher) {
        // An **unmarked** legacy row decodes as `SOURCE_DEPLOYMENT` upstream
        // (`origins::decode_source`), so only the explicit mark is a person's.
        Some((_, _, source)) if source != SOURCE_USER => AppRoute::Deployment,
        _ if added.contains(publisher) => AppRoute::Added,
        Some(_) => AppRoute::Person,
        None => AppRoute::NoRoute,
    }
}

/// **One line of *where your apps come from*** — the accounting surface
/// (`B-77`(3)), which is §2's stage 4 as far as it can honestly go without a
/// holdings record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub publisher: String,
    /// Where we fetch them from, when there is an address.
    pub origin: Option<String>,
    pub route: AppRoute,
    /// The bare identifier a heading uses ([`publisher_heading`]) — never the
    /// publisher's claim about itself (R15).
    pub heading: String,
    /// ⚠ **How many apps we HOLD from them, counted by the caller's launcher
    /// read** — not how many they publish, which we cannot know without
    /// fetching. A publisher with a route and `held: 0` is the ordinary cold
    /// state, and saying *"0"* beside a Browse button is the honest version of
    /// it.
    pub held: usize,
    /// ⭐ How many of their apps are on the person's own list **only because
    /// the person opened them** (`B-257`, [`crate::domain::apps::ran`]) — set
    /// by the caller, and only on a row whose route does not already list the
    /// whole catalog. With it the panel accounts for every card the grid
    /// shows (`AP83`): *mine + deployment + added* hold, plus this.
    pub ran: usize,
}

/// Every publisher this profile has anything to say about, ordered so the
/// person's own tree comes first, then the estate, then the addresses they went
/// and got themselves.
///
/// ⭐ **The population is the union of the registry and what is held**, never a
/// list in the code (`AP77`): a publisher whose origin row is gone but whose
/// catalog is still cached gets a row, because its apps are still on disk and a
/// surface that dropped it would answer *"nothing came from there"* about bytes
/// a person can see.
///
/// ⚠ **`me` always has a row, even at zero.** *"I publish nothing myself"* is
/// an answer to *where do these come from*; an absent row is not.
#[cfg(test)]
pub fn source_rows(
    rows: &[(String, String, String)],
    me: &str,
    held: &std::collections::BTreeMap<String, usize>,
) -> Vec<SourceRow> {
    source_rows_added(rows, me, held, &Added::new())
}

/// [`source_rows`], knowing which publishers the person added — an added
/// publisher with no address and nothing held yet still gets its row, so the
/// way to remove it is never missing.
pub fn source_rows_added(
    rows: &[(String, String, String)],
    me: &str,
    held: &std::collections::BTreeMap<String, usize>,
    added: &Added,
) -> Vec<SourceRow> {
    let mut out: Vec<SourceRow> = Vec::new();
    let push = |publisher: &str, origin: Option<&str>, out: &mut Vec<SourceRow>| {
        if out.iter().any(|r| r.publisher == publisher) {
            return;
        }
        out.push(SourceRow {
            publisher: publisher.to_string(),
            origin: origin.map(str::to_string),
            route: route_for_added(rows, me, publisher, added),
            heading: publisher_heading(publisher, origin),
            held: held.get(publisher).copied().unwrap_or(0),
            ran: 0,
        });
    };

    push(me, None, &mut out);
    for want in [false, true] {
        for (peer, origin, source) in rows {
            if (source == SOURCE_USER) == want {
                push(peer, Some(origin.as_str()), &mut out);
            }
        }
    }
    // Held with no row of any kind — the cached-and-unaddressed case above.
    for publisher in held.keys() {
        push(publisher, None, &mut out);
    }
    for publisher in added {
        push(publisher, None, &mut out);
    }

    // ⛔⛔ **One host, several publishers — and the first version of this view
    // printed the SAME heading on five rows.** Measured in a browser against
    // the local federation, where four publishers plus the apex are all served
    // from `localhost:8456` under path prefixes: every row read
    // *"localhost:8456"*, so the accounting surface could not tell its own rows
    // apart — in a view whose entire job is *which publisher is which*.
    //
    // ⭐ Same rule `publisher_lines` already applies to cards, and derived the
    // same way: over the **final list** (`AP77`), never assumed.
    let population: Vec<(String, Option<String>)> =
        out.iter().map(|r| (r.publisher.clone(), r.origin.clone())).collect();
    for row in out.iter_mut() {
        row.heading = heading_among(&row.publisher, row.origin.as_deref(), &population);
    }
    out
}

/// [`publisher_heading`], **told apart from the others it will be shown
/// beside**.
///
/// ⛔⛔ The defect this exists for: `--register-origin=PEER@ORIGIN` makes *one
/// host, several publishers* an ordinary deployment — the local federation is
/// exactly that — and a heading that is only the host then prints the **same
/// string for every one of them**. Measured in a browser: five rows of *where
/// your apps come from*, all reading `localhost:8456`, in the one view whose
/// job is telling publishers apart.
///
/// `population` is every `(publisher, origin)` the heading will appear
/// alongside, **including this one**; a publisher nobody shares a host with is
/// left alone, which is the same asymmetry [`publisher_lines`] keeps.
pub fn heading_among(
    publisher: &str,
    origin: Option<&str>,
    population: &[(String, Option<String>)],
) -> String {
    let plain = publisher_heading(publisher, origin);
    let shared = population
        .iter()
        .filter(|(p, o)| p != publisher && publisher_heading(p, o.as_deref()) == plain)
        .count();
    if shared == 0 {
        return plain;
    }
    // ⚠ A separator, not a sentence: a heading takes the identifier *into*
    // prose elsewhere, and composing one out of `apps.pub_*` produced *"Apps
    // published by from acme.example"* the first time somebody tried it
    // (`publisher_heading`'s own note).
    format!("{plain} \u{b7} {}", display_fingerprint(publisher))
}

/// **What one card says about where it came from** — `B-77`(1).
///
/// ⭐⭐ **Four arms, and not one of them is the publisher's own words.**
/// `APP-CONVENTION-APPLICATION` **R15**: `publisher_name` is *"the publisher's
/// claim about itself, exactly as trustworthy as the rest of its catalog"*, and
/// a host **[MUST NOT]** present it as verified. So a card's provenance line is
/// built from things the publisher does not assert:
///
/// | arm | what it is |
/// |---|---|
/// | [`Mine`](Self::Mine) | this profile's own tree — no origin, and the peer is us |
/// | [`Origin`](Self::Origin) | **the host we fetched from.** A fact about our own request, not a claim |
/// | [`OriginAmbiguous`](Self::OriginAmbiguous) | ⛔ two publishers served from **one** host, which `publish --register-origin=PEER@ORIGIN` makes an ordinary deployment. The host names both, so it cannot be the whole line |
/// | [`Fingerprint`](Self::Fingerprint) | no host to name — R15's own candidate for *"something the publishers do not assert"* |
///
/// ⚠ **The fingerprint is R12's publisher digest in FULL, and is display
/// only.** ⛔ Never key anything by it — R12's `h` is the **storage key** and
/// this is a sentence a person reads; the two happening to be the same string
/// is not licence to pass one where the other is meant.
///
/// ⛔⛔ **It used to be the first 8 characters, and that was a defect**
/// (`A-115`, arch `ROUTING-2026-11-09-d` §2.1, fixed 2026-11-09). A
/// distinguisher that exists *against an impersonator* must cost more to forge
/// than the impersonation is worth: at 8 hex characters it is **32 bits**, and
/// an attacker generates publisher keys until the prefix matches in hours on
/// one machine. At 16 it is 64 bits. ⚠ **The truncation was not an economy
/// anybody measured** — it was the shorter of two strings, chosen for a card's
/// width, in a value whose only job is to be hard to collide with.
/// ⚠ **R15 names two candidate distinguishers (*"the person's own name for a
/// publisher, or a fingerprint of its peer-id"*) and picks neither**, so this
/// is our choice until that is ruled — routed as a question in
/// `DESIGN-2026-11-05-b` §8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublisherLine {
    /// This profile's own tree.
    Mine,
    /// The host the bytes were fetched from.
    Origin(String),
    /// That host serves more than one publisher in this list, so it is given
    /// **with** the distinguisher rather than instead of it.
    OriginAmbiguous { host: String, fingerprint: String },
    /// No origin to name — a cached catalog whose address is gone, or a
    /// publisher we hold without a route.
    Fingerprint(String),
}

impl PublisherLine {
    /// A stable word per arm, for a diagnostic attribute and for a gate to
    /// assert on — the job [`crate::domain::publication_probe::Publishes::word`] does
    /// one surface over. A fifth arm cannot quietly reuse one.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Mine => "mine",                       // i18n-ignore — a diagnostic key
            Self::Origin(_) => "origin",                // i18n-ignore
            Self::OriginAmbiguous { .. } => "origin-ambiguous", // i18n-ignore
            Self::Fingerprint(_) => "fingerprint",      // i18n-ignore
        }
    }

    /// The line a person reads.
    ///
    /// ⚠ **Composed here rather than in the renderer**, so every arm's wording
    /// is covered by `make test` on the native target — the renderer is
    /// wasm-only and a sentence living there is a sentence no gate reads
    /// (`AP79`'s shape, applied to copy).
    pub fn text(&self) -> String {
        match self {
            Self::Mine => crate::i18n::t("apps.pub_mine", &[]),
            Self::Origin(host) => crate::i18n::t("apps.pub_from", &[("host", host)]),
            Self::OriginAmbiguous { host, fingerprint } => {
                crate::i18n::t("apps.pub_from_fp", &[("host", host), ("fp", fingerprint)])
            }
            Self::Fingerprint(fp) => crate::i18n::t("apps.pub_fp", &[("fp", fp)]),
        }
    }
}

/// R15's display distinguisher: **all 16 hex characters** of R12's publisher
/// digest. ⛔ Display only — see [`PublisherLine`].
///
/// ⛔ **Do not truncate it to make a card narrower.** `A-115` is what that
/// costs; the shortening belongs in the CSS, never in the value.
pub fn display_fingerprint(publisher: &str) -> String {
    crate::domain::apps::identity::publisher_digest(publisher)
}

/// **The bare identifier a heading uses for a publisher** — the host we fetch
/// them from, else R15's fingerprint.
///
/// ⚠ **Never `publisher_name`.** §2.4 carries one and R15 makes it a *claim*;
/// a window heading is the product's own voice, and putting a stranger's
/// self-description there is the impersonation R15 exists to prevent.
///
/// Distinct from [`publisher_line`] because a heading takes the identifier
/// *into* a sentence (*"Apps published by {publisher}"*) while a card's line
/// **is** the sentence — composing one out of the other produced *"Apps
/// published by from acme.example"* on the first try.
pub fn publisher_heading(publisher: &str, origin: Option<&str>) -> String {
    origin
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .and_then(crate::domain::content_site::origins::origin_host)
        .unwrap_or_else(|| display_fingerprint(publisher))
}

/// One publisher's line, with no list to disambiguate against — the browse
/// heading's input, and [`publisher_lines`]' base case.
pub fn publisher_line(publisher: &str, origin: Option<&str>, me: &str) -> PublisherLine {
    let host = origin
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .and_then(crate::domain::content_site::origins::origin_host);
    match host {
        Some(host) => PublisherLine::Origin(host),
        // ⚠ The order matters: a peer that IS us but carries an origin is read
        // as that origin, because that is where the bytes came from. `Mine`
        // means *out of my own tree*, which is the `origin: None` case.
        None if publisher == me => PublisherLine::Mine,
        None => PublisherLine::Fingerprint(display_fingerprint(publisher)),
    }
}

/// One chip of the Apps grid's **publisher row** (`B-133`'s *by publisher*, a
/// filter in the one view rather than a mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublisherChip {
    /// Peer id — the chip's value.
    pub publisher: String,
    /// What the cards' own publisher line says ([`PublisherLine::text`]).
    pub label: String,
    pub count: usize,
}

/// **The publisher row** over the cards' publishers — one chip per publisher
/// in `lines`, labelled with the line its cards carry, counted. Empty when
/// `lines` is ([`publisher_lines`] is empty for a single publisher: nothing to
/// tell apart).
pub fn publisher_chips<'a>(
    card_publishers: impl IntoIterator<Item = &'a str>,
    lines: &std::collections::BTreeMap<String, PublisherLine>,
) -> Vec<PublisherChip> {
    let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for p in card_publishers {
        *counts.entry(p).or_default() += 1;
    }
    lines
        .iter()
        .map(|(publisher, line)| PublisherChip {
            publisher: publisher.clone(),
            label: line.text(),
            count: counts.get(publisher.as_str()).copied().unwrap_or(0),
        })
        .collect()
}

/// The publisher filter as drawn: `chosen` when the row offers it, else `""`
/// (all) — a publisher who left the list must not leave an empty grid nobody
/// can explain ([`crate::domain::apps::category::effective`]'s rule, one row down).
pub fn effective_publisher<'a>(chips: &[PublisherChip], chosen: &'a str) -> &'a str {
    if !chosen.is_empty() && chips.iter().any(|c| c.publisher == chosen) {
        chosen
    } else {
        ""
    }
}

/// ⭐ **The hosts this session asked and never heard from** (`B-257` 12-02 (d)).
///
/// The operator opened the protocol domain on a phone and saw no apps and no
/// reason. Its deployment named both app publishers at `http://localhost:…`,
/// which on a phone is the phone; every fetch failed, the refresh ledger said
/// so, and the Apps window drew *No apps available yet*. A host named here is
/// what would have told them.
///
/// `origins` is every registered `(peer, origin)`; `records` is the ledger's
/// `(peer, outcome is current, outcome is unreachable)`. A peer counts only if
/// something it was asked for **was unreachable and nothing was current** — one
/// artifact that arrived means the host answers, and a *withheld* is an answer.
/// Hosts, deduplicated and sorted, so the line does not churn between renders.
pub fn unreachable_hosts<'a>(
    origins: impl IntoIterator<Item = (&'a str, &'a str)>,
    records: impl IntoIterator<Item = (&'a str, bool, bool)> + Clone,
) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    for (peer, origin) in origins {
        let mine = records.clone().into_iter().filter(|(p, _, _)| *p == peer);
        let (mut current, mut unreachable) = (false, false);
        for (_, c, u) in mine {
            current |= c;
            unreachable |= u;
        }
        if unreachable && !current {
            if let Some(host) = crate::domain::content_site::origins::origin_host(origin) {
                out.insert(host);
            }
        }
    }
    out.into_iter().collect()
}

/// **Which publisher each card names, decided over the WHOLE list.**
///
/// ⭐ **Empty when the list has one publisher, and that is the design.** *"Who
/// published this"* is a question with one answer in a single-publisher
/// deployment, and a line repeating it on every tile is noise — the operator's
/// own constraint (*"most people just want the software"*,
/// `DESIGN-2026-11-05-b` §3). The line appears exactly when there is something
/// to tell apart.
///
/// ⚠ **Derived from the final list, never from a list in the code** (`AP77`):
/// the population is whatever the launcher ended up with, so a deployment that
/// grows a second publisher grows the lines with it and nothing has to be
/// taught about it.
///
/// Takes `(publisher, origin)` per **app** — duplicates expected, since every
/// card of a publisher carries the same pair.
pub fn publisher_lines<'a>(
    rows: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    me: &str,
) -> std::collections::BTreeMap<String, PublisherLine> {
    let mut first_origin: std::collections::BTreeMap<String, Option<String>> =
        std::collections::BTreeMap::new();
    for (publisher, origin) in rows {
        first_origin
            .entry(publisher.to_string())
            .or_insert_with(|| origin.map(str::to_string));
    }
    if first_origin.len() < 2 {
        return std::collections::BTreeMap::new();
    }
    let mut out: std::collections::BTreeMap<String, PublisherLine> = first_origin
        .iter()
        .map(|(publisher, origin)| {
            (publisher.clone(), publisher_line(publisher, origin.as_deref(), me))
        })
        .collect();

    // ⛔ One host, two publishers — the `--register-origin=PEER@ORIGIN` case.
    // Counted over the map rather than assumed absent, because a line that
    // names both publishers identically is R15's own failure (*"a launcher
    // shows two identical tiles, one of which is an impersonation"*).
    let mut per_host: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for line in out.values() {
        if let PublisherLine::Origin(host) = line {
            *per_host.entry(host.clone()).or_default() += 1;
        }
    }
    for (publisher, line) in out.iter_mut() {
        if let PublisherLine::Origin(host) = line {
            if per_host.get(host).copied().unwrap_or(0) > 1 {
                *line = PublisherLine::OriginAmbiguous {
                    host: host.clone(),
                    fingerprint: display_fingerprint(publisher),
                };
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_host_is_unreachable_only_when_nothing_it_was_asked_arrived() {
        let origins = [("pA", "http://localhost:8631"), ("pB", "http://localhost:8634"), ("pC", "https://c.example/x")];
        // pA: every fetch failed. pB: one failed, one arrived. pC: withheld —
        // an answer. pD: not registered, so not ours to name.
        let records = [
            ("pA", false, true),
            ("pA", false, true),
            ("pB", false, true),
            ("pB", true, false),
            ("pC", false, false),
            ("pD", false, true),
        ];
        assert_eq!(unreachable_hosts(origins, records), vec!["localhost:8631".to_string()]);
        // Nothing asked, nothing said.
        assert!(unreachable_hosts(origins, []).is_empty());
    }

    use super::*;
    use crate::domain::content_site::origins::SOURCE_DEPLOYMENT;

    const ME: &str = "2KMine";

    fn row(peer: &str, origin: &str, source: &str) -> (String, String, String) {
        (peer.to_string(), origin.to_string(), source.to_string())
    }

    fn peers_of(got: &[(String, Option<String>)]) -> Vec<String> {
        got.iter().map(|(p, _)| p.clone()).collect()
    }

    /// ⭐⭐ **THE SPLIT, and both halves asserted in one fixture.**
    ///
    /// A gate that only checked the deployment rows survive passes for an
    /// implementation that filters nothing; a gate that only checked the user
    /// row is gone passes for one that filters everything. The registry here
    /// holds both kinds at once, which is the live shape the moment somebody
    /// resolves a name on a federated deployment.
    #[test]
    fn the_estate_is_what_the_deployment_registered_and_never_what_a_resolve_added() {
        let rows = [
            row("2KDeployedA", "https://a.example", SOURCE_DEPLOYMENT),
            row("2KDeployedB", "https://b.example", SOURCE_DEPLOYMENT),
            row("2KResolvedByHand", "https://stranger.example", SOURCE_USER),
        ];
        let got = sources_for(&rows, ME, &AppScope::Estate);
        assert_eq!(
            peers_of(&got),
            // ⭐ This profile first — its own apps are always its own
            // (see the `Estate` arm) — then what the DEPLOYER registered, and
            // never the address the person went and got.
            vec![ME.to_string(), "2KDeployedA".to_string(), "2KDeployedB".to_string()],
            "a `user`-marked route is an address, not an estate the deployer curated"
        );
        assert!(
            got.iter().skip(1).all(|(_, o)| o.is_some()),
            "every FOREIGN estate row can be fetched, or the launcher cannot refresh it"
        );
        assert_eq!(got[0].1, None, "my own tree has no origin to fetch from");

        // …and the stranger is still reachable — by LOOKING at them. The split
        // narrows what is listed unasked; it removes nothing.
        let browsing = sources_for(&rows, ME, &AppScope::Publisher("2KResolvedByHand".into()));
        assert_eq!(
            browsing,
            vec![("2KResolvedByHand".to_string(), Some("https://stranger.example".to_string()))],
        );
    }

    /// ⭐⭐ **The route and the estate are ONE decision, asserted against each
    /// other.** [`AppRoute::in_my_list`] is a second expression of the filter
    /// inside [`sources_for`], and two expressions of one rule is how a
    /// surface starts saying *"the deployment registered this"* about a row the
    /// grid is not showing. Derived over the rows rather than listed (`AP77`),
    /// so a new mark fails here rather than printing a clean run.
    #[test]
    fn the_route_and_the_estate_are_the_same_decision() {
        let rows = [
            row("2KDeployedA", "https://a.example", SOURCE_DEPLOYMENT),
            row("2KLegacyUnmarked", "https://legacy.example", SOURCE_DEPLOYMENT),
            row("2KResolvedByHand", "https://stranger.example", SOURCE_USER),
        ];
        let listed = peers_of(&sources_for(&rows, ME, &AppScope::Estate));
        for (peer, _, _) in &rows {
            assert_eq!(
                route_for(&rows, ME, peer).in_my_list(),
                listed.contains(peer),
                "{peer}: the route says one thing and the grid shows another"
            );
        }
        // Our own peer is in the list by the fallback and is `Mine` either way.
        assert_eq!(route_for(&rows, ME, ME), AppRoute::Mine);
        assert!(AppRoute::Mine.in_my_list());
        // A publisher nobody registered: held bytes, no address.
        assert_eq!(route_for(&rows, ME, "2KGhost"), AppRoute::NoRoute);
        assert!(!AppRoute::NoRoute.in_my_list());
    }

    /// ⭐ *By publisher* is a chip row over the one list: a chip per publisher
    /// with its count, none for one publisher, and a filter naming a publisher
    /// who left the list draws all of it.
    #[test]
    fn the_publisher_row_counts_each_publisher_and_a_stale_choice_draws_all() {
        let cards = ["2KA", "2KA", "2KB", ME];
        let lines = publisher_lines(
            [("2KA", Some("https://a.example")), ("2KB", Some("https://b.example")), (ME, None)],
            ME,
        );
        let chips = publisher_chips(cards, &lines);
        let counts: Vec<(&str, usize)> = chips.iter().map(|c| (c.publisher.as_str(), c.count)).collect();
        assert_eq!(counts, [("2KA", 2), ("2KB", 1), (ME, 1)]);
        assert_eq!(effective_publisher(&chips, "2KB"), "2KB");
        assert_eq!(effective_publisher(&chips, "2KGone"), "", "a publisher no longer here: all");
        assert_eq!(effective_publisher(&chips, ""), "");
        let one = publisher_lines([("2KA", Some("https://a.example"))], ME);
        assert!(publisher_chips(["2KA"], &one).is_empty(), "one publisher: no row");
    }

    /// ⭐ **`B-133`: a publisher the person ADDED is in their list — and only
    /// the adding does it.** The same agreement as above, with the record:
    /// a looked-up address the person then added, an added publisher with no
    /// address, and a deployment publisher the person also added (still the
    /// deployment's — adding changes nothing there).
    #[test]
    fn an_added_publisher_is_in_the_list_and_the_route_says_so() {
        let rows = [
            row("2KDeployedA", "https://a.example", SOURCE_DEPLOYMENT),
            row("2KLookedUp", "https://looked.example", SOURCE_USER),
            row("2KLookedUpAdded", "https://added.example", SOURCE_USER),
        ];
        let added: Added = ["2KLookedUpAdded", "2KNoAddress", "2KDeployedA"].iter().map(|s| s.to_string()).collect();
        let listed = sources_for_added(&rows, ME, &AppScope::Estate, &added, &[]);
        let peers = peers_of(&listed);
        for peer in ["2KDeployedA", "2KLookedUp", "2KLookedUpAdded", "2KNoAddress", "2KGhost"] {
            assert_eq!(
                route_for_added(&rows, ME, peer, &added).in_my_list(),
                peers.contains(&peer.to_string()),
                "{peer}: the route says one thing and the grid shows another"
            );
        }
        assert_eq!(route_for_added(&rows, ME, "2KLookedUpAdded", &added), AppRoute::Added);
        assert_eq!(route_for_added(&rows, ME, "2KNoAddress", &added), AppRoute::Added);
        assert_eq!(route_for_added(&rows, ME, "2KDeployedA", &added), AppRoute::Deployment);
        assert_eq!(route_for_added(&rows, ME, "2KLookedUp", &added), AppRoute::Person, "looking up is not adding");
        assert!(listed.contains(&("2KLookedUpAdded".to_string(), Some("https://added.example".to_string()))), "fetched from its address");
        assert!(listed.contains(&("2KNoAddress".to_string(), None)), "held, no address: listed, not fetched");
        let shown = source_rows_added(&rows, ME, &std::collections::BTreeMap::new(), &added);
        assert!(shown.iter().any(|r| r.publisher == "2KNoAddress" && r.route == AppRoute::Added), "an added row always has a row to remove it from");
    }

    /// Every arm carries its own word and its own sentence — the
    /// `PublisherLine::word` rule, applied to the route.
    #[test]
    fn every_route_arm_has_a_distinct_word_and_a_sentence() {
        let arms =
            [AppRoute::Mine, AppRoute::Deployment, AppRoute::Person, AppRoute::Added, AppRoute::NoRoute];
        let mut words: Vec<&str> = arms.iter().map(|r| r.word()).collect();
        words.sort_unstable();
        let before = words.len();
        words.dedup();
        assert_eq!(words.len(), before, "two arms share a word: {words:?}");
        for arm in arms {
            assert!(!arm.text().is_empty(), "{arm:?} has no sentence");
        }
    }

    /// ⭐ **The accounting surface's order is the answer to the question.** The
    /// person's own tree first, then what the deployer put there, then the
    /// addresses they went and got — so *"where do these come from"* reads
    /// top-down from *mine* to *theirs*.
    #[test]
    fn where_these_come_from_is_ordered_mine_then_the_estate_then_my_own_routes() {
        let rows = [
            row("2KResolvedByHand", "https://stranger.example", SOURCE_USER),
            row("2KDeployedA", "https://a.example", SOURCE_DEPLOYMENT),
        ];
        let mut held = std::collections::BTreeMap::new();
        held.insert("2KDeployedA".to_string(), 4usize);
        held.insert("2KGhost".to_string(), 1usize);

        let got = source_rows(&rows, ME, &held);
        assert_eq!(
            got.iter().map(|r| r.publisher.as_str()).collect::<Vec<_>>(),
            vec![ME, "2KDeployedA", "2KResolvedByHand", "2KGhost"],
        );
        assert_eq!(got[0].route, AppRoute::Mine);
        assert_eq!(got[1].route, AppRoute::Deployment);
        assert_eq!(got[1].held, 4, "what we HOLD from them, not what they publish");
        assert_eq!(got[2].route, AppRoute::Person);
        assert_eq!(got[2].held, 0, "a route with nothing fetched yet is an honest zero");
        // ⭐ Held with no registered address: a row, because the bytes are on
        // disk and a person can see them.
        assert_eq!(got[3].route, AppRoute::NoRoute);
        assert_eq!(got[3].origin, None);
        assert_eq!(got[3].held, 1);
        // The heading is never the publisher's own claim: a host, else R15's
        // fingerprint.
        assert_eq!(got[1].heading, "a.example");
        assert_eq!(got[3].heading, display_fingerprint("2KGhost"));
    }

    /// ⛔⛔ **One host serving several publishers must not print one heading
    /// five times** — the defect a browser found in this very view, on the
    /// local federation where every publisher sits behind one host under a
    /// path prefix. The accounting surface's whole job is *which publisher is
    /// which*.
    #[test]
    fn publishers_sharing_one_host_are_told_apart_in_the_heading() {
        let rows = [
            row("2KAlpha", "http://localhost:8456/alpha", SOURCE_DEPLOYMENT),
            row("2KBeta", "http://localhost:8456/beta", SOURCE_DEPLOYMENT),
            row("2KSolo", "https://solo.example", SOURCE_DEPLOYMENT),
        ];
        let got = source_rows(&rows, ME, &std::collections::BTreeMap::new());
        let head = |p: &str| {
            got.iter().find(|r| r.publisher == p).map(|r| r.heading.clone()).unwrap()
        };
        assert_ne!(head("2KAlpha"), head("2KBeta"), "two rows, one host, one heading");
        assert!(head("2KAlpha").starts_with("localhost:8456 \u{b7} "), "{}", head("2KAlpha"));
        assert!(head("2KAlpha").ends_with(&display_fingerprint("2KAlpha")));
        // ⭐ …and the publisher nobody shares a host with is left alone — the
        // same asymmetry `publisher_lines` keeps for cards.
        assert_eq!(head("2KSolo"), "solo.example");

        // ⚠⚠ **And the BROWSE heading is the same string**, because a person
        // who presses a row must land on a window that names what they
        // pressed. Two call sites, one function — the first version had the
        // row disambiguated and the heading not, which is worse than neither.
        let population: Vec<(String, Option<String>)> =
            rows.iter().map(|(p, o, _)| (p.clone(), Some(o.clone()))).collect();
        assert_eq!(
            heading_among("2KAlpha", Some("http://localhost:8456/alpha"), &population),
            head("2KAlpha"),
        );
        assert_eq!(
            heading_among("2KSolo", Some("https://solo.example"), &population),
            "solo.example",
        );
    }

    /// ⚠ **This profile always has a row, even publishing nothing.** *"I
    /// publish none myself"* is an answer; an absent row is not.
    #[test]
    fn my_own_tree_has_a_row_at_zero() {
        let got = source_rows(&[], ME, &std::collections::BTreeMap::new());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].publisher, ME);
        assert_eq!(got[0].held, 0);
        assert_eq!(got[0].route, AppRoute::Mine);
    }

    /// An **unmarked** legacy row stays in the estate. Those rows predate the
    /// mark and every one was written by a deployment adopt, so the safe
    /// reading is the one that keeps a working deployment working.
    #[test]
    fn a_row_written_before_the_marks_existed_is_still_the_deployments() {
        // `origins::decode_source` answers `deployment` for an entity with no
        // `source` key; this fixture is that answer, which is the value a real
        // listing hands us.
        let rows = [row("2KLegacy", "https://legacy.example", SOURCE_DEPLOYMENT)];
        assert_eq!(
            peers_of(&sources_for(&rows, ME, &AppScope::Estate)),
            vec![ME.to_string(), "2KLegacy".to_string()]
        );
    }

    /// ⛔ **A profile whose ONLY registered origins are user-added falls back to
    /// its own tree, not to an empty grid.**
    ///
    /// This is the arm a filter written as *"drop the user rows"* gets wrong by
    /// omission: with the foreign list emptied, the local fallback has to fire,
    /// or pressing *Open in Site Browser* once would **empty** somebody's
    /// launcher instead of filling it. Same defect, opposite sign.
    #[test]
    fn a_registry_of_nothing_but_hand_added_routes_falls_back_to_my_own_tree() {
        let rows = [row("2KStranger", "https://stranger.example", SOURCE_USER)];
        assert_eq!(
            sources_for(&rows, ME, &AppScope::Estate),
            vec![(ME.to_string(), None)],
            "the local baked set is the estate when the deployment registered none"
        );
    }

    /// The plain `make serve` case: nothing registered at all.
    #[test]
    fn an_empty_registry_is_my_own_tree() {
        assert_eq!(
            sources_for(&[], ME, &AppScope::Estate),
            vec![(ME.to_string(), None)]
        );
    }

    /// My own peer is never fetched from an origin, however it got into the
    /// registry — `peer == me` rows are owned content, already local.
    #[test]
    fn my_own_peer_is_read_from_my_own_tree_on_both_arms() {
        let rows = [row(ME, "https://me.example", SOURCE_DEPLOYMENT)];
        assert_eq!(sources_for(&rows, ME, &AppScope::Estate), vec![(ME.to_string(), None)]);
        assert_eq!(
            sources_for(&rows, ME, &AppScope::Publisher(ME.into())),
            vec![(ME.to_string(), None)],
            "aiming at myself is my own list, not a fetch from my own origin"
        );
    }

    /// ⭐ **Browsing a publisher with no registered address is a row with no
    /// origin, never an empty list.**
    ///
    /// An empty list would fall through to whatever the surface does with
    /// nothing — and the surface's "nothing" is the estate, so the person would
    /// press *browse their apps* and be shown **their own launcher**, which is
    /// the most confusing possible outcome. A row with no origin shows what is
    /// cached and fetches nothing.
    #[test]
    fn browsing_a_publisher_we_have_no_address_for_still_reads_what_is_cached() {
        let rows = [row("2KOther", "https://other.example", SOURCE_DEPLOYMENT)];
        assert_eq!(
            sources_for(&rows, ME, &AppScope::Publisher("2KUnrouted".into())),
            vec![("2KUnrouted".to_string(), None)],
        );
    }

    /// A browse is **exactly one** publisher, whatever else is registered — the
    /// property that makes *"whose apps am I looking at"* answerable at all.
    #[test]
    fn a_browse_reads_one_publisher_and_only_one() {
        let rows = [
            row("2KA", "https://a.example", SOURCE_DEPLOYMENT),
            row("2KB", "https://b.example", SOURCE_DEPLOYMENT),
            row("2KC", "https://c.example", SOURCE_USER),
        ];
        for who in ["2KA", "2KB", "2KC"] {
            let got = sources_for(&rows, ME, &AppScope::Publisher(who.into()));
            assert_eq!(got.len(), 1, "a browse is one publisher: {got:?}");
            assert_eq!(got[0].0, who);
        }
    }

    // -- what a card says about where it came from (`B-77`(1)) ------------

    /// ⭐⭐ **One publisher, no line.** The question *"who published this"* has
    /// one answer in a single-publisher deployment, and a line repeating it on
    /// every tile is noise the operator ruled out in advance (*"most people
    /// just want the software"*).
    ///
    /// ⚠ Asserted with **two apps**, so this cannot pass merely because the
    /// list is short: the population that matters is distinct *publishers*, not
    /// rows.
    #[test]
    fn a_single_publisher_grid_says_nothing_about_publishers() {
        let rows = [("2KOnlyPub", Some("https://only.example")), ("2KOnlyPub", Some("https://only.example"))];
        assert!(publisher_lines(rows, ME).is_empty());
        // …and the own-tree case, which is every plain `make serve` profile.
        assert!(publisher_lines([(ME, None), (ME, None)], ME).is_empty());
    }

    /// Two publishers, two lines, each naming **the host we fetched from** —
    /// never what the publisher calls itself (R15).
    #[test]
    fn two_publishers_each_get_the_host_their_bytes_came_from() {
        let rows = [
            ("2KFoundation", Some("https://entitychurch.org")),
            ("2KLab", Some("https://lab.entitychurch.org/")),
        ];
        let got = publisher_lines(rows, ME);
        assert_eq!(
            got.get("2KFoundation"),
            Some(&PublisherLine::Origin("entitychurch.org".into()))
        );
        assert_eq!(
            got.get("2KLab"),
            Some(&PublisherLine::Origin("lab.entitychurch.org".into()))
        );
        for line in got.values() {
            assert!(!line.text().is_empty(), "every line owes a sentence");
        }
    }

    /// ⛔⛔ **One host, two publishers — the `--register-origin=PEER@ORIGIN`
    /// case, and the one R15 is written about.**
    ///
    /// *"Where two held publishers' apps would be shown with the same name, a
    /// host distinguishes them by something the publishers do not assert …
    /// without this a launcher shows two identical tiles, one of which is an
    /// impersonation."* A host is not a name a publisher asserts — but it still
    /// names **both** of them, so it cannot be the whole line.
    ///
    /// ⚠ Both halves: the colliding pair gains the distinguisher **and** a
    /// third publisher on its own host does not (a fix that appended the
    /// fingerprint everywhere would pass a one-sided gate and make every card
    /// unreadable).
    #[test]
    fn two_publishers_on_one_host_are_told_apart_and_the_third_is_left_alone() {
        let rows = [
            ("2KShareA", Some("https://shared.example")),
            ("2KShareB", Some("https://shared.example")),
            ("2KAlone", Some("https://alone.example")),
        ];
        let got = publisher_lines(rows, ME);
        for who in ["2KShareA", "2KShareB"] {
            match got.get(who) {
                Some(PublisherLine::OriginAmbiguous { host, fingerprint }) => {
                    assert_eq!(host, "shared.example");
                    assert_eq!(fingerprint, &display_fingerprint(who));
                }
                other => panic!("one host naming two publishers must say which: {other:?}"),
            }
        }
        assert_eq!(
            got.get("2KAlone"),
            Some(&PublisherLine::Origin("alone.example".into())),
            "a publisher whose host names only them needs no distinguisher"
        );
        // The two distinguishers are DIFFERENT, which is the entire point.
        assert_ne!(got.get("2KShareA"), got.get("2KShareB"));
        assert_ne!(got["2KShareA"].text(), got["2KShareB"].text());
    }

    /// No origin and not us → R15's fingerprint, because there is no host to
    /// name and the peer-id itself is 45 characters of Base58.
    #[test]
    fn a_publisher_with_no_route_is_named_by_a_fingerprint() {
        let rows = [("2KRouteless", None), ("2KRouted", Some("https://routed.example"))];
        let got = publisher_lines(rows, ME);
        assert_eq!(
            got.get("2KRouteless"),
            Some(&PublisherLine::Fingerprint(display_fingerprint("2KRouteless")))
        );
        assert_eq!(got.get("2KRouted"), Some(&PublisherLine::Origin("routed.example".into())));
    }

    /// My own tree reads as mine, beside somebody else's.
    #[test]
    fn my_own_apps_say_so_when_they_sit_beside_a_publishers() {
        let got = publisher_lines([(ME, None), ("2KThem", Some("https://them.example"))], ME);
        assert_eq!(got.get(ME), Some(&PublisherLine::Mine));
    }

    /// ⛔⛔ **`A-115` — the displayed fingerprint shows EVERY hex character of
    /// R12's digest**, because it is a distinguisher against an impersonator
    /// and its only defence is the cost of generating a key that collides.
    ///
    /// **This is a security gate, not a formatting one.** The assertion is on
    /// the **count of characters**, with the bits it buys named, because that
    /// is the quantity an attacker prices: 8 characters is 32 bits (hours on
    /// one machine), 16 is 64. The previous version of this test asserted
    /// `len() == 8` and `r12.starts_with(&fp)` — **it passed on the defect, and
    /// would have passed on a 4-character fingerprint too**, because a prefix
    /// assertion is satisfied by every truncation there is. ⇒ `AP85`: a gate
    /// has to be able to fail on the thing it is named after.
    #[test]
    fn the_display_fingerprint_shows_all_64_bits_of_r12s_digest() {
        let fp = display_fingerprint("2KOurs");
        let r12 = crate::domain::apps::identity::publisher_digest("2KOurs");
        assert_eq!(r12.len(), 16, "R12's `h` is 8 bytes = 16 hex characters");
        assert_eq!(
            fp.len(),
            16,
            "A-115: 16 hex characters = 64 bits. 8 would be 32, forgeable in hours"
        );
        assert_eq!(fp, r12, "nothing is dropped on the way to a person's eye");
        // ⚠ Still display only: equal strings are not interchangeable values.
        // The rule lives in `display_fingerprint`'s doc and in `identity`'s;
        // this test pins the WIDTH, which is the part an attacker prices.
        //
        // Two publishers, two fingerprints — the property a distinguisher owes.
        assert_ne!(display_fingerprint("2KOurs"), display_fingerprint("2KTheirs"));
    }

    /// ⭐ **Four arms, four words, four distinct sentences.**
    ///
    /// The words are what a browser gate reads (the sentences are translated in
    /// thirty locales); the sentences are what a person reads, and two arms
    /// rendering alike is a card that cannot say which case it is in. The count
    /// is asserted so a fifth arm has to come back here.
    #[test]
    fn every_publisher_line_has_its_own_word_and_its_own_sentence() {
        let all = [
            PublisherLine::Mine,
            PublisherLine::Origin("a.example".into()),
            PublisherLine::OriginAmbiguous {
                host: "a.example".into(),
                fingerprint: "12345678".into(),
            },
            PublisherLine::Fingerprint("12345678".into()),
        ];
        let words: std::collections::BTreeSet<&str> = all.iter().map(|l| l.word()).collect();
        assert_eq!(words.len(), all.len(), "two arms share a word: {words:?}");
        let texts: std::collections::BTreeSet<String> = all.iter().map(|l| l.text()).collect();
        assert_eq!(texts.len(), all.len(), "two arms render as one sentence: {texts:?}");
        for l in &all {
            assert!(!l.text().is_empty(), "{} owes a sentence", l.word());
            // A key with no catalog entry renders as the key itself, in thirty
            // locales — so the sentence must not still look like a key.
            assert!(!l.text().starts_with("apps."), "{} renders its own key: {}", l.word(), l.text());
        }
        // The ambiguous arm must carry BOTH facts into its sentence, or it is
        // the `Origin` arm with extra steps.
        let amb = &all[2];
        assert!(amb.text().contains("a.example") && amb.text().contains("12345678"), "{}", amb.text());
    }

    /// ⚠ **A heading takes the identifier into a sentence; a card's line IS the
    /// sentence** — and composing one from the other produced *"Apps published
    /// by from acme.example"* on the first attempt. Pinned so they cannot be
    /// merged by a later tidy-up.
    #[test]
    fn a_heading_names_a_publisher_and_does_not_wrap_it_in_a_sentence() {
        assert_eq!(publisher_heading("2KPub", Some("https://acme.example/x")), "acme.example");
        assert_eq!(publisher_heading("2KPub", Some("   ")), display_fingerprint("2KPub"));
        assert_eq!(publisher_heading("2KPub", None), display_fingerprint("2KPub"));
        // The line for the same publisher is a sentence ABOUT that identifier,
        // and therefore longer than it.
        let line = publisher_line("2KPub", Some("https://acme.example"), ME);
        assert!(
            line.text().len() > "acme.example".len(),
            "the card's line is a sentence, not a bare host: {}",
            line.text()
        );
    }

    /// The field form round-trips, and ⚠ **whitespace is absence** — a stored
    /// `" "` must not build a source row for a publisher whose id is a space.
    #[test]
    fn a_subject_field_round_trips_and_whitespace_is_absence() {
        assert_eq!(AppScope::from_subject(""), AppScope::Estate);
        assert_eq!(AppScope::from_subject("   "), AppScope::Estate);
        assert_eq!(AppScope::from_subject(" 2KPub "), AppScope::Publisher("2KPub".into()));
        assert_eq!(AppScope::Estate.subject(), "");
        assert_eq!(AppScope::Publisher("2KPub".into()).subject(), "2KPub");
        assert!(!AppScope::Estate.is_browsing());
        assert!(AppScope::Publisher("2KPub".into()).is_browsing());
        for s in ["", "2KPub"] {
            assert_eq!(AppScope::from_subject(s).subject(), s, "round trip: {s:?}");
        }
    }
}
