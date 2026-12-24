//! ⏱ **What one pass over a published feed costs, in requests** (operator 12-15 (d): *"20 to 30 seconds
//! for it to load the feed"* from entitycoreprotocol.org, after following it).
//!
//! The Feed window's pass dials nobody (`domain::feed::feed_keep::window_pass`, `NoDialing`), so its
//! whole cost is the published leg, and `exchange::ensure_current` awaits each read before the next.
//! **Requests × the origin's round trip is the latency floor.** Measured 12-15 (d): 1 post 11, 10 posts
//! 54, 50 posts (the window) 255, and the next pass, nothing changed, the same.
//!
//! ⭐ **A budget since 12-15 (f)** (core-rust `7a078a7b`, ours): a pass over a root that has not moved
//! reads the root and stops (the published leg's conditional read), and a pass reads the manifest once
//! (`SignedSession::for_one_walk`; it had been 117 of the 255). Measured at that pin: first pass 8 · 30 ·
//! 138, next pass **3 · 3 · 3**. Tests only.

use std::cell::Cell;
use std::pin::Pin;
use std::rc::Rc;

use entity_sdk::exchange::{Intent, Trigger, Unlimited};
use entity_sdk_feed::current::{ensure_feed_current, Legs, PassOutcome, PublishedLeg};
use entity_sdk_published::http::{BinSource, Freshness, PollError};

use crate::adapters::entity::peers::Peers;
use crate::domain::feed::feed_publish::tests::{published_origin, Origin};

/// The fixture origin, counting what it is asked.
struct Counting {
    inner: Origin,
    asked: Rc<Cell<usize>>,
}

impl BinSource for Counting {
    fn get(&self, url: String, freshness: Freshness) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, PollError>>>> {
        self.asked.set(self.asked.get() + 1);
        self.inner.get(url, freshness)
    }
}

/// The root's manifest, its signature, and one slack.
const WARM_BUDGET: usize = 3;
const COLD_BASE: usize = 10;
const COLD_PER_POST: usize = 3;

#[test]
fn a_pass_over_an_unmoved_published_feed_costs_its_root_and_a_first_pass_about_three_requests_a_post() {
    let mut counts = Vec::new();
    for n in [1usize, 10, 50] {
        let (dir, author) = published_origin(n);
        let peers = Peers::new_direct();
        let dispatch = peers.dispatch_handle(peers.primary_peer_id()).expect("a direct peer dispatches");
        let asked = Rc::new(Cell::new(0));
        let run = |asked: &Rc<Cell<usize>>| {
            let legs = Legs {
                live: None,
                published: Some(PublishedLeg::new("", &author, Rc::new(Counting { inner: Origin(dir.path().into()), asked: asked.clone() }))),
                mirrors: Vec::new(),
            };
            crate::domain::feed::feed_read::block_on(ensure_feed_current(&dispatch, &author, legs, &Intent::None, Trigger::Need, &Unlimited, 1_000.0))
        };
        let first = run(&asked);
        assert_eq!(first.outcome, PassOutcome::Updated, "{first:?}");
        let cold = asked.replace(0);
        run(&asked);
        let warm = asked.get();
        println!("feed-pass-requests: {n} post(s): first pass {cold} request(s), next pass {warm}");
        counts.push((n, cold, warm));
    }
    // ⛔ A warm pass costs the root, whatever the feed holds: the 12-15 (d) defect was 255 here.
    for (n, _, warm) in &counts {
        assert!(*warm <= WARM_BUDGET, "{n} post(s): a pass over an unmoved root made {warm} requests: {counts:?}");
    }
    // A cold pass walks, at most about three requests a post (the manifest no longer once a key).
    for (n, cold, _) in &counts {
        assert!(*cold <= COLD_BASE + COLD_PER_POST * n, "{n} post(s): a first pass made {cold} requests: {counts:?}");
    }
}
