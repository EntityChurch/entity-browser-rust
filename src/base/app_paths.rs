//! ⭐ **Moved to `convention/` (`entity-browser-convention`)** — the app's tree
//! addresses, which every host writes to, window or none (`DESIGN-2026-11-27-j`
//! S3, slice 2 of `DESIGN-2026-11-27-a` §6). Re-exported here so no call site
//! changed. **Add a path builder there, not here.**
//!
//! The two tests below stay in the app on purpose: they hold the convention
//! against modules only the app has (the feed's published namespace, the Apps
//! window's watch set).

pub use entity_browser_convention::app_paths::*;

#[cfg(test)]
mod tests {
    use super::*;

    /// **`GUIDE-PEER-CONCERNS-AND-NAMESPACES` §4.1b's `[MUST NOT]`, given an
    /// enforcement point.**
    ///
    /// `app/` is two address spaces with one spelling: `app/{app-id}/` is
    /// **private** state claimed by writing with no registry, and
    /// `app/{convention}/` is a **published** namespace a convention pins. An
    /// application whose `{app-id}` equals a declared convention namespace
    /// writes its private workspace over that convention's published index —
    /// which is the collision we filed as `A-67` and arch ruled on 2026-09-16
    /// by closing the convention set rather than by moving the feed's paths.
    ///
    /// ⭐ **The rule's whole affordance is that the forbidden set is small,
    /// closed and published, so an app can check it without asking anyone** —
    /// and a rule nobody checks is a rule with no enforcement point. This is the
    /// check. **The count is asserted** so the set growing is a decision
    /// somebody makes here rather than a silent widening: §4.1b says outright
    /// that if it grows past a handful, partition-by-root should be revisited.
    #[test]
    fn our_app_id_is_not_a_declared_convention_namespace() {
        // §4.1b as landed, verbatim. One row today.
        const DECLARED: &[&str] = &["feed"];

        assert_eq!(
            DECLARED.len(),
            1,
            "§4.1b's set grew — read it, and note the guide's own instruction to \
             revisit partition-by-root once it is past a handful"
        );
        assert!(
            !DECLARED.contains(&APP_ID),
            "`{APP_ID}` is a declared convention namespace, so this app's private \
             workspace at app/{APP_ID}/… is being written over a published index"
        );

        // And the other direction, which is the one a later reader gets wrong:
        // the rule is about the app-id SEGMENT, not about the string appearing
        // anywhere in a path. Our own feed keys live under `app/feed/` on
        // purpose and are the convention's, not ours.
        assert!(
            crate::domain::feed::index_head_key().starts_with("app/feed/"),
            "the convention's own namespace is what the exclusion protects"
        );
        assert!(
            !workspace_path(APP_ID, "P", "x").contains("/app/feed/"),
            "our private workspace does not land in the convention's namespace"
        );
    }

    /// Every prefix the Apps window watches (`views::games` wires exactly these)
    /// must stay clear of the workspace: a save under a watched prefix rebuilds
    /// the player and restarts the running app — the asset-index bug again.
    #[test]
    fn the_workspace_is_outside_every_prefix_the_apps_window_watches() {
        let work = app_workspace_prefix(APP_ID, "P", "alpine-0123456789abcdef");
        assert_eq!(work, "/P/app/entity-browser/apps/work/alpine-0123456789abcdef/");
        let mut watched = vec![
            app_saves_prefix(APP_ID, "P"),
            app_backups_prefix(APP_ID, "P"),
            window_state_path(APP_ID, "P", 1),
        ];
        watched.extend(crate::domain::apps::paths::launcher_watch_prefixes("P", "apps"));
        for w in &watched {
            assert!(
                !work.starts_with(w.as_str()) && !w.starts_with(work.as_str()),
                "the Apps window watches {w}, which overlaps the workspace {work}"
            );
        }
    }
}
