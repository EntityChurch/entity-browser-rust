//! **A link in a site page that names an address, not a page** (`B-472`; arch SITE link draft 1, LR-1/2/3/7;
//! `DESIGN-2026-12-23-c` §1, §1.3).
//!
//! Two spellings reach here, and both mean *show this address in this app*:
//!
//! - `entity+ref://{peer}/{path}`, REFERENCE §3.1's form (LR-1). Recognised here, before `classify_link`, until the
//!   SDK's classifier has the arm (the design's §7: no pin move for 0.12.0).
//! - `{base}/?open=entity+ref://{peer}/…`, **this app's own** link form (`crate::domain::open_link`), which papers'
//!   pages already carry (LR-7). Followed only at a base this reader **knows for the peer the reference names**: this
//!   page's own base, or that peer's row in the origin registry. That is the rule that makes a page read on ANOTHER
//!   domain work (§1.3): a page of `{peer}` on screen over HTTP means the reader holds that row, so the link is followed
//!   in place exactly when the app can read what it names. ⛔ **Never by shape at an unknown base** (LR-7's
//!   `MUST NOT`): anything else leaves as it does today, in a new tab.
//!
//! ⛔ **A link writes nothing** (LR-4): no origin row is learnt from a link's base, even where one would let a read
//! succeed. Learning where a peer lives stays the Registry Browser's act.
//!
//! Pure, so `make test` reaches every arm; the click paths in `crate::shell::dom::content_site` only spot a
//! [`candidate`], and the app decides with the registry in hand (`EntityApp::follow_page_link`).

use crate::base::entity_ref::EntityRef;
use crate::domain::open_link::{OpenLink, Step};
use crate::domain::open_target::{self, Routing};

/// Why a link that names an address was not followed — three facts LR-3 keeps apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// It begins `entity+ref:` and is not §3.1's form. Refused, never re-read as a page path.
    Malformed,
    /// A pin names bytes and no place, so no window shows it.
    Pinned,
    /// A live address no window in this app shows.
    NoViewer,
}

impl Refusal {
    /// The i18n key of the sentence that says so.
    pub fn message_key(self) -> &'static str {
        match self {
            Refusal::Malformed => "contentsite.link_malformed",
            Refusal::Pinned => "contentsite.link_pinned",
            Refusal::NoViewer => "contentsite.link_no_viewer",
        }
    }
}

/// What following the link does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// A page of a site: the surface that was clicked goes there, as with any cross-peer page link. Carries the
    /// `entity://` page link the surface's own `navigate` reads.
    Page(String),
    /// Open these windows in the running app, in front (`EntityApp::apply_open_links`).
    Open(Vec<OpenLink>),
    /// Not ours to read: hand it to the browser as a link leaving the system, as today.
    Out,
    /// Not followed, and the person is told why.
    Refused(Refusal),
}

/// Where this page is served — what *this base* means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    /// `window.location.origin`.
    pub origin: String,
    /// The origin plus the path the app is served under (`/` stripped), so a deployment under a prefix knows its
    /// own `{base}/?open=` form.
    pub base: String,
}

/// **Is this href one the app must decide?** Only these leave the click path the page links already take, so every
/// other link keeps today's behaviour exactly. By shape only — the decision is [`decide`]'s.
pub fn candidate(href: &str) -> bool {
    let h = href.trim();
    if is_ref_scheme(h) {
        return true;
    }
    let lower = h.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && strip_fragment(h).split_once('?').is_some_and(|(_, q)| q.split('&').any(|p| p.starts_with("open=")))
}

/// **Decide what following `href` does.** `base_of(peer)` is that peer's row in the origin registry, expanded
/// (`deployment_config::expand_origin`: `""` is this origin); `None` when this reader does not know where it lives.
pub fn decide(href: &str, here: &Here, base_of: &dyn Fn(&str) -> Option<String>) -> Follow {
    let h = href.trim();
    if is_ref_scheme(h) {
        return match EntityRef::parse_uri(h) {
            Ok(target) => follow_one(target),
            Err(_) => Follow::Refused(Refusal::Malformed),
        };
    }
    let Some((base, query)) = strip_fragment(h).split_once('?') else {
        return Follow::Out;
    };
    // Every key must be `open`: a `layout`, a `site`, a theme is the other app's to read, with its own document.
    if query.split('&').filter(|p| !p.is_empty()).any(|p| !p.starts_with("open=")) {
        return Follow::Out;
    }
    let steps = crate::domain::open_link::steps_from_query(query);
    let mut targets = Vec::new();
    for step in &steps {
        let Step::Open(value) = step else { return Follow::Out };
        // Only the fully-qualified form: `app:<id>` means the READER's list, not the author's.
        let Ok(target) = EntityRef::parse_uri(value.trim()) else { return Follow::Out };
        let known = same_base(base, &here.base) || base_of(target.peer()).is_some_and(|b| same_base(base, &b));
        if !known {
            return Follow::Out;
        }
        targets.push(target);
    }
    match targets.len() {
        0 => Follow::Out,
        1 => follow_one(targets.remove(0)),
        _ => Follow::Open(targets.into_iter().map(window_for).collect()),
    }
}

/// One address: a page navigates the surface, anything else opens its window.
fn follow_one(target: EntityRef) -> Follow {
    if let Some(page) = page_link(&target) {
        return Follow::Page(page);
    }
    match window_for(target) {
        OpenLink::Refused { why, .. } => Follow::Refused(match why {
            PINNED => Refusal::Pinned,
            _ => Refusal::NoViewer,
        }),
        link => Follow::Open(vec![link]),
    }
}

const PINNED: &str = "a pin names bytes, not a place to open"; // i18n-ignore — a log field
const NO_VIEWER: &str = "no window shows that address"; // i18n-ignore — a log field

/// The window that shows `target`, as a boot link's step reads it.
fn window_for(target: EntityRef) -> OpenLink {
    let value = open_target::write(Some(&target));
    match open_target::route(&target) {
        Routing::Viewer(window_type) => OpenLink::Window { window_type, target },
        Routing::Unaddressed => OpenLink::Refused { value, why: PINNED },
        Routing::NoViewer { .. } => OpenLink::Refused { value, why: NO_VIEWER },
    }
}

/// `entity://{peer}/sites/{site}[/pages/{page}]` when `target` names one site's page; `None` for anything else,
/// a publisher's whole `/sites` included (that opens the Site Browser on the list).
fn page_link(target: &EntityRef) -> Option<String> {
    let EntityRef::Live { peer, path, .. } = target else { return None };
    let site = open_target::payload(target, open_target::SITES_SEGMENT)?;
    (!site.trim_matches('/').is_empty()).then(|| format!("entity://{peer}{path}"))
}

/// `entity+ref:` in any case — the static export's own test, so the two never disagree.
fn is_ref_scheme(h: &str) -> bool {
    open_target::is_reference(h)
}

fn strip_fragment(h: &str) -> &str {
    h.split_once('#').map_or(h, |(a, _)| a)
}

/// One base, compared as written down: scheme and host in any case, a trailing `/` or `/index.html` ignored.
fn same_base(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && a == b
}

fn norm(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_suffix("/index.html").unwrap_or(s).trim_end_matches('/');
    match s.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
            let path = if path.is_empty() { String::new() } else { format!("/{path}") };
            format!("{}://{}{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), path)
        }
        None => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ES: &str = "2K5PncAA2v6koAJ7DGrqMYf34qYqc7Gi9sxxoM7FCXrGEE";
    const EC: &str = "2KGQXaFXhx2XojVr7ZGr6Pme1LiiTceLjFV1TUWyeXEXLQ";

    fn at(origin: &str) -> Here {
        Here { origin: origin.into(), base: origin.into() }
    }
    /// The reader on entitycoreprotocol.org that walked the Registry Browser to entitysystem.org's site.
    fn walked(peer: &str) -> Option<String> {
        (peer == ES).then(|| "https://entitysystem.org".to_string())
    }
    fn nothing(_: &str) -> Option<String> {
        None
    }
    fn windows(f: &Follow) -> Vec<(&'static str, String)> {
        match f {
            Follow::Open(ls) => ls
                .iter()
                .map(|l| match l {
                    OpenLink::Window { window_type, target } => (*window_type, open_target::write(Some(target))),
                    other => panic!("expected a window, got {other:?}"),
                })
                .collect(),
            other => panic!("expected windows, got {other:?}"),
        }
    }

    #[test]
    fn only_a_reference_or_a_query_with_open_is_a_candidate() {
        assert!(candidate(&format!("entity+ref://{ES}/app/repos")));
        assert!(candidate(&format!("ENTITY+REF://{ES}/app/repos")));
        assert!(candidate("entity+ref:broken"));
        assert!(candidate(&format!("https://entitysystem.org/?open=entity+ref://{ES}/app/repos")));
        assert!(candidate("https://example.org/?a=1&open=x"));
        // Every other link keeps today's path.
        for h in ["guides/self-hosting", "/guides", "site:other/page", "entity://P/sites/s/pages/p", "#top",
                  "https://example.org/", "https://example.org/?opener=1", "https://example.org/#?open=x", "mailto:a@b"] {
            assert!(!candidate(h), "{h}");
        }
    }

    #[test]
    fn a_reference_to_a_repository_opens_the_repositories_window() {
        let f = decide(&format!("entity+ref://{ES}/app/repos/entity-browser-rust"), &at("https://x.org"), &nothing);
        assert_eq!(windows(&f), vec![("Repositories", format!("entity+ref://{ES}/app/repos/entity-browser-rust"))]);
    }

    #[test]
    fn a_reference_to_a_page_navigates_the_surface() {
        let f = decide(&format!("entity+ref://{ES}/sites/the-entity-system-main/pages/guides"), &at("https://x.org"), &nothing);
        assert_eq!(f, Follow::Page(format!("entity://{ES}/sites/the-entity-system-main/pages/guides")));
        // A publisher's whole list of sites is no page: it opens the Site Browser on the list.
        let f = decide(&format!("entity+ref://{ES}/sites"), &at("https://x.org"), &nothing);
        assert_eq!(windows(&f), vec![("Site Browser", format!("entity+ref://{ES}/sites"))]);
    }

    #[test]
    fn three_refusals_say_three_things() {
        // Falsified: a malformed reference re-read as a path would be a Page or Out, never Refused.
        assert_eq!(decide("entity+ref:x", &at("https://x.org"), &nothing), Follow::Refused(Refusal::Malformed));
        assert_eq!(decide("entity+ref://", &at("https://x.org"), &nothing), Follow::Refused(Refusal::Malformed));
        assert_eq!(decide(&format!("entity+ref://{ES}/no/such/kind"), &at("https://x.org"), &nothing), Follow::Refused(Refusal::NoViewer));
        let pinned = EntityRef::pin(ES, entity_hash::Hash::compute("test/note", b"bytes")).to_uri().expect("a pin writes");
        assert_eq!(decide(&pinned, &at("https://x.org"), &nothing), Follow::Refused(Refusal::Pinned));
    }

    #[test]
    fn our_own_form_on_our_own_base_opens_in_the_app() {
        let href = format!("https://entitysystem.org/?open=entity+ref://{ES}/app/repos");
        assert_eq!(windows(&decide(&href, &at("https://entitysystem.org"), &nothing)), vec![("Repositories", format!("entity+ref://{ES}/app/repos"))]);
        // Spelling of the base does not matter; a percent-encoded value is read as the boot reads it.
        let enc = format!("HTTPS://EntitySystem.org/index.html?open=entity%2Bref%3A%2F%2F{ES}%2Fapp%2Fbuilds");
        assert_eq!(windows(&decide(&enc, &at("https://entitysystem.org"), &nothing)), vec![("Builds", format!("entity+ref://{ES}/app/builds"))]);
    }

    /// ⭐ The operator's walk (12-23 (d)): entitycoreprotocol.org, the Registry Browser, entitysystem.org's site.
    #[test]
    fn on_another_domain_the_link_is_followed_where_the_reader_knows_the_peer() {
        let ecp = at("https://entitycoreprotocol.org");
        let href = format!("https://entitysystem.org/?open=entity+ref://{ES}/app/repos");
        assert_eq!(windows(&decide(&href, &ecp, &walked)), vec![("Repositories", format!("entity+ref://{ES}/app/repos"))]);
        // Falsified: without the row the walk wrote, it leaves as it does today.
        assert_eq!(decide(&href, &ecp, &nothing), Follow::Out);
        // A third domain this reader cannot place leaves too, to the domain that can.
        let church = format!("https://entitychurch.org/?open=entity%2Bref%3A%2F%2F{EC}%2Fapp%2Frepos%2Fcatalog");
        assert_eq!(decide(&church, &ecp, &walked), Follow::Out);
    }

    #[test]
    fn a_known_base_vouches_only_for_its_own_peer() {
        // entitysystem.org is known for ES, not for EC: a link there naming EC is not inferred.
        let href = format!("https://entitysystem.org/?open=entity+ref://{EC}/app/repos");
        assert_eq!(decide(&href, &at("https://entitycoreprotocol.org"), &walked), Follow::Out);
    }

    /// Arch `-23-e` BR-23e-1 (LR-7 Am. 2): a `via` hint never makes a base known. The carried reference names
    /// `far.example` as its own origin and the link is at `far.example`; with no row for that peer, it leaves.
    #[test]
    fn a_via_hint_in_the_carried_reference_never_makes_its_base_known() {
        let href = format!("https://far.example/?open=entity+ref://{EC}/app/repos?via=origin:https://far.example");
        assert_eq!(decide(&href, &at("https://entitysystem.org"), &walked), Follow::Out);
        // The same link, once the reader holds that base for that peer, is followed.
        let held = |peer: &str| (peer == EC).then(|| "https://far.example".to_string());
        assert_eq!(windows(&decide(&href, &at("https://entitysystem.org"), &held)).len(), 1);
    }

    #[test]
    fn never_by_shape_at_another_base() {
        let here = at("https://entitysystem.org");
        assert_eq!(decide(&format!("https://example.org/?open=entity+ref://{ES}/app/repos"), &here, &nothing), Follow::Out);
        // `app:<id>` means the reader's list, not the author's.
        assert_eq!(decide("https://entitysystem.org/?open=app:sudoku", &here, &nothing), Follow::Out);
        // Any other key is the other app's to read.
        assert_eq!(decide(&format!("https://entitysystem.org/?open=entity+ref://{ES}/app/repos&layout=x"), &here, &nothing), Follow::Out);
        assert_eq!(decide(&format!("https://entitysystem.org/?site=a&open=entity+ref://{ES}/app/repos"), &here, &nothing), Follow::Out);
        // A path under the base is not the base.
        assert_eq!(decide(&format!("https://entitysystem.org/other/?open=entity+ref://{ES}/app/repos"), &here, &nothing), Follow::Out);
    }

    #[test]
    fn a_prefixed_deployment_knows_its_own_form() {
        let here = Here { origin: "https://h.org".into(), base: "https://h.org/es".into() };
        let href = format!("https://h.org/es/?open=entity+ref://{ES}/app/repos");
        assert_eq!(windows(&decide(&href, &here, &nothing)).len(), 1);
        assert_eq!(decide(&format!("https://h.org/?open=entity+ref://{ES}/app/repos"), &here, &nothing), Follow::Out);
    }

    #[test]
    fn several_opens_open_several_windows_and_a_page_among_them_is_a_window() {
        let href = format!(
            "https://entitysystem.org/?open=entity+ref://{ES}/app/repos&open=entity+ref://{ES}/sites/the-entity-system-main/pages/guides"
        );
        let w = windows(&decide(&href, &at("https://entitysystem.org"), &nothing));
        assert_eq!(w.iter().map(|(t, _)| *t).collect::<Vec<_>>(), vec!["Repositories", "Site Browser"]);
    }
}
