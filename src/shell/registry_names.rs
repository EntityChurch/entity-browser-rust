//! ⭐ **What the pinned registry calls a peer** (`B-450`; the operator, 12-22: *"it just shows these
//! keys IDs"*), and the one way a window asks the registry walk to read its names.
//!
//! A publisher this page knows only from the deployment's origin registry is not one of the person's
//! connections, so it is never read for the name it gives itself (`adapters::connectivity::
//! self_names` reads connections, over a link already open). The deployment's pinned registry binds
//! a name to it, and the registry walk (`domain::apps::registry_walk`) already reads which publisher
//! each name resolves to and keeps it on this page. [`registry_name_of`] reads that back the other
//! way; [`start_pass`] is the walk's one starter, for every window that shows publishers.
//!
//! ⛔ **Shown, never bound**, as a self-name is: the name is the registry's, shown as `name ✓`
//! (`views::registry_named`) and ranked above the name a peer gives itself (`views::label_of`), and it
//! never enters a name of the person's.
//!
//! ⚠ [`registry_name_of`] reads every record the walk kept: cheap for a deployment's registry of a
//! handful of names, and the walk's own caveat (*a per-reader walk, it does not scale*) holds here.

use crate::adapters::entity::peers::Peers;
use crate::domain::apps::registry_walk;

/// The name the pinned registry binds to `pid`, as this page last read it: the first in the
/// registry's own listing order. `None`: no registry pinned, never walked, or no name resolves to it.
pub fn registry_name_of(peers: &Peers, pid: &str) -> Option<String> {
    let (pin, _) = crate::shell::session_config::pinned_registry()?;
    let port = peers.folder_peer(peers.system_peer_id());
    let names = registry_walk::names(&port, &pin.peer_id)?;
    let reads = registry_walk::reads(&port, &pin.peer_id);
    first_name_for(&names, &reads, pid)
}

/// [`registry_name_of`] over what was read: a name in the CURRENT listing whose read resolved to
/// `pid` (a name the registry dropped names nobody, AP77).
pub fn first_name_for(
    names: &registry_walk::Names,
    reads: &std::collections::BTreeMap<String, registry_walk::Read>,
    pid: &str,
) -> Option<String> {
    names
        .names
        .iter()
        .find(|n| reads.get(*n).and_then(|r| r.publisher.as_deref()) == Some(pid))
        .cloned()
}

thread_local! {
    /// One walk at a time on this page, whichever window asked.
    static WALKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a pass is reading now.
pub fn walking() -> bool {
    WALKING.with(|w| w.get())
}

/// ⭐ **Start one pass of the registry walk**, unless one is reading: the listing when it is due, then
/// the next [`registry_walk::CHUNK`] names never read or read longest ago. A walk whose every name was
/// read recently fetches nothing. `landed` is called as each name lands and when the pass ends.
/// `false`: nothing started (no registry pinned, a pin without its key, no writer, or already walking).
#[cfg(target_arch = "wasm32")]
pub fn start_pass(
    peers: &Peers,
    window: Option<crate::base::ids::WindowId>,
    landed: impl Fn() + 'static,
) -> bool {
    if walking() {
        return false;
    }
    let Some((pin, _)) = crate::shell::session_config::pinned_registry() else { return false };
    let Some(session) = crate::domain::content_site::session_cache::session_for(&pin.peer_id, &pin.origin) else {
        tracing::warn!(registry = %pin.peer_id, "registry walk: the pin carries no key");
        return false;
    };
    let me = peers.system_peer_id().to_string();
    let Some(writer) = peers.dispatch_handle(&me) else { return false };
    let names = registry_walk::names(&peers.folder_peer(&me), &pin.peer_id);
    let reads = registry_walk::reads(&peers.folder_peer(&me), &pin.peer_id);
    // What I hold of every catalog a walked publisher or a route names — captured now, because
    // nothing borrows `Peers` across the await.
    let mut held = std::collections::BTreeMap::new();
    let known = reads
        .values()
        .filter_map(|r| r.publisher.clone())
        .chain(crate::domain::content_site::origins::list_origins_marked(peers, &me).into_iter().map(|(p, _, _)| p));
    for p in known {
        let art = crate::domain::content_site::foreign_cache::ForeignArtifact::ApplicationCatalog { peer: p.clone() };
        held.insert(p, crate::domain::content_site::foreign_cache::held_hash_at(&peers.folder_peer(&me), &art));
    }
    let pass = registry_walk::Pass {
        me,
        registry: pin.peer_id.clone(),
        session,
        names,
        reads,
        held,
        writer,
        policy: crate::domain::content_site::named_site::ResolverPolicy {
            max_ttl_ms: crate::shell::session_config::active_resolver_ceiling_ms(),
        },
        now: js_sys::Date::now() as u64,
        chunk: registry_walk::CHUNK,
    };
    WALKING.with(|w| w.set(true));
    let landed = std::rc::Rc::new(landed);
    wasm_bindgen_futures::spawn_local(async move {
        let src = crate::shell::monitor::CountingSource::new(
            crate::domain::content_site::http_poll::FetchBinSource,
            crate::shell::monitor::window_note(window),
        );
        let each = landed.clone();
        let n = registry_walk::run_pass(&src, pass, move || each()).await;
        tracing::info!(read = n, "registry walk: pass done");
        WALKING.with(|w| w.set(false));
        landed();
    });
    true
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start_pass(_peers: &Peers, _window: Option<crate::base::ids::WindowId>, _landed: impl Fn() + 'static) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use registry_walk::{Carries, Names, Read};

    fn read(name: &str, publisher: Option<&str>) -> (String, Read) {
        let r = Read {
            name: name.into(),
            publisher: publisher.map(str::to_string),
            origin: None,
            carries: Carries::NoApps,
            at: 0,
        };
        (name.to_string(), r)
    }

    /// ⭐ `B-450`: a publisher is named by the first name in the registry's listing that resolves to it;
    /// a name the listing no longer carries names nobody, and a name that did not resolve names nobody.
    #[test]
    fn a_publisher_is_named_by_the_first_listed_name_that_resolves_to_it() {
        let names = Names { names: vec!["entitychurch.org".into(), "church.example".into()], complete: true, at: 0 };
        let reads = [
            read("church.example", Some("2KGMV")),
            read("entitychurch.org", Some("2KGMV")),
            read("dropped.example", Some("2KOld")),
            read("broken.example", None),
        ]
        .into_iter()
        .collect();
        assert_eq!(first_name_for(&names, &reads, "2KGMV").as_deref(), Some("entitychurch.org"));
        assert_eq!(first_name_for(&names, &reads, "2KOld"), None, "not in the current listing");
        assert_eq!(first_name_for(&names, &reads, "2KNone"), None);
    }
}
