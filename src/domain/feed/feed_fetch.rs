//! The published legs of a feed read: `OriginFeedSource` (an author's tree at an HTTP origin, under
//! their signed root) and `OriginMirrorSource` (a gatherer's mirror). **Both moved to
//! `feed-host::origin`** (B-324 slice 4c) and are re-exported here.
//!
//! ⭐ **The poller and the second walker are gone** (B-324 4e): `FeedPoller`, `walk_route`,
//! `feed_route::reduce` and their states held a feed in one window's memory and walked it beside the
//! SDK's `exchange::ensure_current`. A feed is now made current by `feed-host::current` (the duty on
//! every peer, a window's verb through `act`) and held in the tree; the window reads it there.

#[cfg(not(target_arch = "wasm32"))] // its readers here are the native publish path and tests (the page reads the held copy, B-324 4e)
pub use entity_sdk_feed::origin::*;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::rc::Rc;
    use entity_sdk_feed::current::WINDOW;

    // -- the real source, against a real published origin -------------------

    /// **THE GATE FOR [`OriginFeedSource`]: a feed read the way the browser will
    /// read one.**
    ///
    /// Nothing here is a double. A real projector publishes and signs a tree on
    /// disk; `OriginFeedSource` pins the author **by peer id alone**, and the
    /// walk goes through the manifest, the root signature, the trie and the
    /// two-hop pointer/blob fetch before a single entry is decoded. The only
    /// thing the browser swaps is which [`BinSource`] carries the bytes.
    #[test]
    fn a_published_feed_reads_back_through_the_real_signed_origin_source() {
        use crate::domain::feed::feed_publish::tests::{published_origin, Origin};
        let (dir, author) = published_origin(5);

        let src = OriginFeedSource::new("", &author, Rc::new(Origin(dir.path().into())))
            .expect("a canonical peer id pins its own tree");
        let read = crate::domain::feed::feed_read::block_on(crate::domain::feed::feed_read::read_feed(&src, &author, WINDOW))
            .expect("the feed reads over the signed origin");

        assert_eq!(read.len(), 5);
        assert!(
            read.iter().all(|r| r.attribution == crate::domain::feed::feed_read::Attribution::Signed),
            "FEED-R2 survives the trie walk — the signatures came back too"
        );
    }

    /// **THE ANTI-VACUITY HALF, and the first version of it did not measure what
    /// its own name claimed.**
    ///
    /// Asking the origin for a peer it does not host returns a **404** — a real
    /// property, and a much weaker one than *"the signature refused a
    /// substituted tree"*, which is what the doc comment said. Measured, not
    /// assumed: the error was
    /// `NoIndex { detail: "manifest: origin served no such entity (HTTP 404)" }`.
    /// ***If nothing you opened contradicted you, you did not run a check.***
    ///
    /// So this **performs the substitution**: the author's whole published
    /// subtree is copied to the stranger's peer segment, so every path a pinned
    /// reader asks for resolves and serves real, well-formed, correctly-hashed
    /// entities. The only thing wrong with them is **whose they are** — which is
    /// exactly what a hostile origin can do and what a content hash cannot
    /// notice. The pin is the whole defence, and this is the only test here that
    /// makes it do any work.
    ///
    /// The refusal, measured: `Verify("peer_id mismatch: expected <stranger>,
    /// got <author>")`. Asserted **by reason** below rather than by `is_err()`,
    /// because this test has already been green once for the wrong one.
    #[test]
    fn a_substituted_tree_is_refused_even_though_every_byte_in_it_is_valid() {
        use crate::domain::feed::feed_publish::tests::{other_author_id, published_origin, Origin};
        let (dir, author) = published_origin(3);
        let stranger = other_author_id();

        // The control: served under its real author, this tree is a good feed.
        let honest = OriginFeedSource::new("", &author, Rc::new(Origin(dir.path().into()))).unwrap();
        assert_eq!(
            crate::domain::feed::feed_read::block_on(crate::domain::feed::feed_read::read_feed(&honest, &author, WINDOW))
                .map(|r| r.len()),
            Ok(3),
            "the control: these exact bytes ARE a readable feed"
        );

        // The substitution — the same bytes, under somebody else's name.
        copy_tree(&dir.path().join(&author), &dir.path().join(&stranger));

        let substituted =
            OriginFeedSource::new("", &stranger, Rc::new(Origin(dir.path().into())))
                .expect("the stranger's peer id is canonical — pinning is not the check");
        let out = crate::domain::feed::feed_read::block_on(crate::domain::feed::feed_read::read_feed(
            &substituted,
            &stranger,
            WINDOW,
        ));
        // **Assert the REASON, not `is_err()`.** The first version of this test
        // was green on a 404, which is how it came to exist — so a regression
        // that moved the paths and reinstated the 404 would look identical to a
        // working pin. Measured: the refusal is
        // `Verify("peer_id mismatch: expected <stranger>, got <author>")`.
        let detail = format!("{out:?}");
        assert!(out.is_err(), "a substituted tree must not be served: {detail}");
        assert!(
            detail.contains("mismatch"),
            "and it must be REFUSED by the pin, not merely missing — a 404 here \
             would mean the substitution never happened: {detail}"
        );
        assert!(
            !detail.contains("404"),
            "a 404 means the copy did not land and this gate measured nothing: {detail}"
        );
    }

    pub(crate) fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &dest);
            } else {
                std::fs::copy(entry.path(), dest).unwrap();
            }
        }
    }

    /// A peer id that does not embed its own key is refused **at construction**,
    /// and the message says so rather than reporting a missing feed.
    ///
    /// Same distinction `Unattributed::KeyNotInPeerId` draws one layer up:
    /// *"we cannot verify this"* is not *"this author has nothing"*.
    #[test]
    fn an_unpinnable_author_is_refused_with_a_reason_and_not_an_empty_feed() {
        use crate::domain::feed::feed_publish::tests::{published_origin, Origin};
        let (dir, _) = published_origin(1);
        let Err(err) = OriginFeedSource::new("", "not-a-peer-id", Rc::new(Origin(dir.path().into())))
        else {
            panic!("an unpinnable author has no verifiable tree and must be refused")
        };
        assert!(err.contains("does not carry its own key"), "and it says why: {err}");
    }
}
