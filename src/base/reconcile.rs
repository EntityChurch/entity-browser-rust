//! **The order half of redrawing a window in place** (`B-270`): which live child
//! each freshly rendered child becomes, and what is inserted, removed or moved.
//!
//! Generic over [`Children`] so the decisions are tested natively; the DOM
//! implementation, and the patching of a matched pair, are `shell::dom::morph`.
//!
//! ## The rules
//!
//! 1. **A kind is a shape (node type + tag + an `<input>`'s type) plus a key.** A
//!    keyed fresh child only ever becomes the live child with the same key and
//!    shape (in order, when a key repeats).
//! 2. **Unkeyed children are paired by the longest run they share**, in order —
//!    not by a guess about the next few siblings. So a notice that goes away above
//!    a form leaves the form matched, where a look-ahead took the notice's
//!    look-alike two places down for it and rebuilt the form (`B-270`, 12-06
//!    review). Among look-alikes the earlier pairing wins, which is position:
//!    two `div`s that swap places, or a conditional `div` above another, still
//!    trade state. A window whose blocks or rows come and go keys them.
//! 3. **A move is the last resort.** Moving a node is a remove plus an insert: it
//!    blurs a focused field inside and reloads an `<iframe>`. A live child nothing
//!    fresh claims is REMOVED where it stands, and of the children that are kept,
//!    the longest run already in the right order stays put and only the rest
//!    move. One row renamed to the bottom of a list is one move, not one per row
//!    it passed.
//!
//! Each side's children are read once, so a long list costs a table, not a
//! scan per row. The unkeyed pairing is quadratic in the children that differ
//! (the common head and tail are trimmed first); past [`ALIGN_CELLS`] it falls
//! back to position.

use std::collections::HashMap;

/// The most cells the unkeyed pairing's table may take before it pairs by
/// position instead: two lists of ~700 children that differ throughout.
pub const ALIGN_CELLS: usize = 500_000;

/// A tree the reconcile can read and rearrange.
pub trait Children {
    type Node: Clone + PartialEq;
    fn first_child(&self, parent: &Self::Node) -> Option<Self::Node>;
    fn next_sibling(&self, node: &Self::Node) -> Option<Self::Node>;
    /// Node type, tag and an `<input>`'s type: two nodes of one shape can
    /// become each other.
    fn shape(&self, node: &Self::Node) -> String;
    fn key(&self, node: &Self::Node) -> Option<String>;
    /// Insert `node` into `parent` before `before` (at the end when `None`),
    /// taking it from wherever it is.
    fn insert_before(&self, parent: &Self::Node, node: &Self::Node, before: Option<&Self::Node>);
    fn remove(&self, parent: &Self::Node, node: &Self::Node);
    /// `fresh` will be `live`: take `fresh` out of its parent, then make `live`
    /// match it (attributes, properties, and its own children by this module).
    fn matched(&self, live: &Self::Node, fresh: &Self::Node);
}

/// One side's children, read once.
struct Side<N> {
    nodes: Vec<N>,
    shapes: Vec<String>,
    keys: Vec<Option<String>>,
}

fn read<C: Children>(c: &C, parent: &C::Node) -> Side<C::Node> {
    let mut side = Side { nodes: Vec::new(), shapes: Vec::new(), keys: Vec::new() };
    let mut n = c.first_child(parent);
    while let Some(node) = n {
        side.shapes.push(c.shape(&node));
        side.keys.push(c.key(&node));
        n = c.next_sibling(&node);
        side.nodes.push(node);
    }
    side
}

/// Make `live`'s children match `fresh`'s. `fresh` is emptied: each child is
/// either moved into `live` (new) or handed to [`Children::matched`].
pub fn reconcile<C: Children>(c: &C, live: &C::Node, fresh: &C::Node) {
    let l = read(c, live);
    let f = read(c, fresh);
    let pair = pairing(&l, &f);

    // Rule 3: what nothing claims goes first, where it stands.
    let mut claimed = vec![false; l.nodes.len()];
    for j in pair.iter().flatten() {
        claimed[*j] = true;
    }
    for (j, node) in l.nodes.iter().enumerate() {
        if !claimed[j] {
            c.remove(live, node);
        }
    }

    // Of what is kept, the longest run already in order stays; the rest are
    // placed before their successor, from the end back.
    let order: Vec<usize> = pair.iter().flatten().copied().collect();
    let mut stays = vec![false; l.nodes.len()];
    for j in longest_increasing(&order) {
        stays[j] = true;
    }
    let mut next: Option<C::Node> = None;
    for (i, p) in pair.iter().enumerate().rev() {
        let node = match p {
            Some(j) => {
                let node = l.nodes[*j].clone();
                if !stays[*j] {
                    c.insert_before(live, &node, next.as_ref());
                }
                node
            }
            None => {
                c.insert_before(live, &f.nodes[i], next.as_ref());
                f.nodes[i].clone()
            }
        };
        next = Some(node);
    }
    // Patched after the order is settled, in document order.
    for (i, p) in pair.iter().enumerate() {
        if let Some(j) = p {
            c.matched(&l.nodes[*j], &f.nodes[i]);
        }
    }
}

/// For each fresh child, the live child it becomes (an index into `l`), if any.
fn pairing<N>(l: &Side<N>, f: &Side<N>) -> Vec<Option<usize>> {
    let mut pair = vec![None; f.nodes.len()];

    // Rule 1: keyed, by key and shape, in order among repeats.
    let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, k) in l.keys.iter().enumerate().rev() {
        if let Some(k) = k {
            by_key.entry(k.as_str()).or_default().push(j);
        }
    }
    for (i, k) in f.keys.iter().enumerate() {
        let Some(k) = k else { continue };
        let Some(js) = by_key.get_mut(k.as_str()) else { continue };
        if let Some(pos) = js.iter().rposition(|&j| l.shapes[j] == f.shapes[i]) {
            pair[i] = Some(js.remove(pos));
        }
    }

    // Rule 2: unkeyed, by their longest common run.
    let fu: Vec<usize> = (0..f.nodes.len()).filter(|&i| f.keys[i].is_none()).collect();
    let lu: Vec<usize> = (0..l.nodes.len()).filter(|&j| l.keys[j].is_none()).collect();
    let same = |a: usize, b: usize| f.shapes[fu[a]] == l.shapes[lu[b]];
    let (n, m) = (fu.len(), lu.len());
    // The common head and tail need no table.
    let mut head = 0;
    while head < n && head < m && same(head, head) {
        pair[fu[head]] = Some(lu[head]);
        head += 1;
    }
    let mut tail = 0;
    while tail < n - head && tail < m - head && same(n - 1 - tail, m - 1 - tail) {
        pair[fu[n - 1 - tail]] = Some(lu[m - 1 - tail]);
        tail += 1;
    }
    let (rn, rm) = (n - head - tail, m - head - tail);
    if rn == 0 || rm == 0 {
        return pair;
    }
    if (rn + 1) * (rm + 1) > ALIGN_CELLS {
        for k in 0..rn.min(rm) {
            if same(head + k, head + k) {
                pair[fu[head + k]] = Some(lu[head + k]);
            }
        }
        return pair;
    }
    // dp[a][b]: the longest common run of fresh[a..] and live[b..] (middle only).
    let w = rm + 1;
    let mut dp = vec![0u32; (rn + 1) * w];
    for a in (0..rn).rev() {
        for b in (0..rm).rev() {
            dp[a * w + b] = if same(head + a, head + b) {
                1 + dp[(a + 1) * w + b + 1]
            } else {
                dp[(a + 1) * w + b].max(dp[a * w + b + 1])
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    while a < rn && b < rm {
        if same(head + a, head + b) && dp[a * w + b] == 1 + dp[(a + 1) * w + b + 1] {
            pair[fu[head + a]] = Some(lu[head + b]);
            a += 1;
            b += 1;
        } else if dp[(a + 1) * w + b] >= dp[a * w + b + 1] {
            a += 1; // a fresh child with no partner: new
        } else {
            b += 1; // a live child with no partner: removed
        }
    }
    pair
}

/// The values of `seq` that form its longest strictly increasing run — the
/// kept children already in order, which therefore need not move.
fn longest_increasing(seq: &[usize]) -> Vec<usize> {
    // tails[k]: index into `seq` of the smallest tail of a run of length k+1.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; seq.len()];
    for (i, &v) in seq.iter().enumerate() {
        let k = tails.partition_point(|&t| seq[t] < v);
        if k > 0 {
            prev[i] = tails[k - 1];
        }
        if k == tails.len() {
            tails.push(i);
        } else {
            tails[k] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut i = tails.last().copied().unwrap_or(usize::MAX);
    while i != usize::MAX {
        out.push(seq[i]);
        i = prev[i];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Item {
        tag: String,
        key: Option<String>,
        parent: Option<usize>,
        children: Vec<usize>,
    }

    /// An arena tree that counts what the reconcile did to the LIVE side.
    #[derive(Default)]
    struct Arena {
        nodes: RefCell<Vec<Item>>,
        moves: RefCell<usize>,
        live_root: usize,
    }

    impl Arena {
        fn node(&self, spec: &str, parent: Option<usize>) -> usize {
            let (tag, key) = match spec.split_once('#') {
                Some((t, k)) => (t.to_string(), Some(k.to_string())),
                None => (spec.to_string(), None),
            };
            let mut nodes = self.nodes.borrow_mut();
            nodes.push(Item { tag, key, parent, children: vec![] });
            let id = nodes.len() - 1;
            if let Some(p) = parent {
                nodes[p].children.push(id);
            }
            id
        }
        fn root(&self, children: &[&str]) -> (usize, Vec<usize>) {
            let r = self.node("root", None);
            let ids = children.iter().map(|s| self.node(s, Some(r))).collect();
            (r, ids)
        }
        fn kids(&self, p: usize) -> Vec<usize> {
            self.nodes.borrow()[p].children.clone()
        }
        fn spec(&self, n: usize) -> String {
            let nodes = self.nodes.borrow();
            match &nodes[n].key {
                Some(k) => format!("{}#{k}", nodes[n].tag),
                None => nodes[n].tag.clone(),
            }
        }
        fn detach(&self, n: usize) {
            let mut nodes = self.nodes.borrow_mut();
            if let Some(p) = nodes[n].parent.take() {
                nodes[p].children.retain(|&c| c != n);
            }
        }
    }

    impl Children for Arena {
        type Node = usize;
        fn first_child(&self, p: &usize) -> Option<usize> {
            self.nodes.borrow()[*p].children.first().copied()
        }
        fn next_sibling(&self, n: &usize) -> Option<usize> {
            let nodes = self.nodes.borrow();
            let p = nodes[*n].parent?;
            let sibs = &nodes[p].children;
            let i = sibs.iter().position(|c| c == n)?;
            sibs.get(i + 1).copied()
        }
        fn shape(&self, n: &usize) -> String {
            self.nodes.borrow()[*n].tag.clone()
        }
        fn key(&self, n: &usize) -> Option<String> {
            self.nodes.borrow()[*n].key.clone()
        }
        fn insert_before(&self, p: &usize, n: &usize, before: Option<&usize>) {
            if self.nodes.borrow()[*n].parent == Some(self.live_root) {
                *self.moves.borrow_mut() += 1;
            }
            self.detach(*n);
            let mut nodes = self.nodes.borrow_mut();
            let i = before.and_then(|b| nodes[*p].children.iter().position(|c| c == b)).unwrap_or(nodes[*p].children.len());
            nodes[*p].children.insert(i, *n);
            nodes[*n].parent = Some(*p);
        }
        fn remove(&self, _p: &usize, n: &usize) {
            self.detach(*n);
        }
        fn matched(&self, _live: &usize, fresh: &usize) {
            self.detach(*fresh);
        }
    }

    /// Reconcile `live` to `fresh`; return the live ids after, and the move count.
    fn run(live: &[&str], fresh: &[&str]) -> (Arena, Vec<usize>, Vec<usize>, usize) {
        let mut a = Arena::default();
        let (lr, before) = a.root(live);
        a.live_root = lr;
        let (fr, _) = a.root(fresh);
        reconcile(&a, &lr, &fr);
        let after = a.kids(lr);
        let specs: Vec<String> = after.iter().map(|&n| a.spec(n)).collect();
        assert_eq!(specs, fresh.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "the live children must end as the fresh ones");
        assert!(a.kids(fr).is_empty(), "fresh must be emptied");
        let moves = *a.moves.borrow();
        (a, before, after, moves)
    }

    #[test]
    fn a_keyed_row_deleted_above_others_moves_none_of_them() {
        let (_, before, after, moves) = run(&["tr#a", "tr#b", "tr#c", "tr#d"], &["tr#a", "tr#c", "tr#d"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![before[0], before[2], before[3]], "every surviving row is the same node");
    }

    #[test]
    fn many_vanished_keyed_rows_still_leave_the_block_below_in_place() {
        let mut live: Vec<String> = (0..20).map(|i| format!("tr#{i}")).collect();
        live.push("div".into());
        let live: Vec<&str> = live.iter().map(String::as_str).collect();
        let (_, before, after, moves) = run(&live, &["div"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![*before.last().unwrap()], "the block is matched where it stands");
    }

    #[test]
    fn an_unkeyed_notice_that_goes_away_above_a_block_does_not_move_it() {
        let (_, before, after, moves) = run(&["p", "div", "ul"], &["div", "ul"]);
        assert_eq!(moves, 0, "the block below a vanished notice is matched where it stands");
        assert_eq!(after, vec![before[1], before[2]]);
    }

    #[test]
    fn an_unkeyed_notice_above_a_keyed_list_goes_without_moving_the_rows() {
        let (_, before, after, moves) = run(&["p", "tr#a", "tr#b"], &["tr#a", "tr#b"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![before[1], before[2]]);
    }

    #[test]
    fn a_keyed_reorder_keeps_every_row_and_moves_only_what_changed_place() {
        let (_, before, after, moves) = run(&["tr#a", "tr#b", "tr#c"], &["tr#c", "tr#a", "tr#b"]);
        assert_eq!(after, vec![before[2], before[0], before[1]], "a reorder keeps each row's node");
        assert_eq!(moves, 1, "one row changed place");
    }

    #[test]
    fn a_keyed_row_inserted_mid_list_is_new_and_the_rest_stay_put() {
        let (_, before, after, moves) = run(&["tr#a", "tr#c"], &["tr#a", "tr#b", "tr#c"]);
        assert_eq!(moves, 0);
        assert_eq!((after[0], after[2]), (before[0], before[1]));
        assert!(!before.contains(&after[1]), "the inserted row is new");
    }

    #[test]
    fn an_unkeyed_row_inserted_above_look_alikes_is_new_and_they_keep_their_nodes() {
        let (_, before, after, moves) = run(&["p", "div", "div"], &["p", "span", "div", "div"]);
        assert_eq!(moves, 0);
        assert_eq!((after[0], after[2], after[3]), (before[0], before[1], before[2]));
    }

    #[test]
    fn an_unkeyed_child_inserted_above_its_next_siblings_match_is_new() {
        // The fresh `div` is above a `p` that matches the live `p`: make the `div`
        // new rather than reach past the `p` for a look-alike.
        let (_, before, after, moves) = run(&["p", "div"], &["div", "p", "div"]);
        assert_eq!(moves, 0);
        assert!(!before.contains(&after[0]));
        assert_eq!((after[1], after[2]), (before[0], before[1]));
    }

    #[test]
    fn a_changed_kind_is_replaced_and_trailing_extras_go() {
        let (_, before, after, moves) = run(&["div", "p", "span", "em"], &["div", "ul"]);
        assert_eq!(moves, 0);
        assert_eq!(after[0], before[0]);
        assert!(!before.contains(&after[1]));
    }

    #[test]
    fn a_key_that_changes_is_a_different_child() {
        let (_, before, after, _) = run(&["div#x"], &["div#y"]);
        assert!(!before.contains(&after[0]));
    }

    #[test]
    fn a_wanted_keyed_node_passed_over_is_moved_not_dropped() {
        // `tr#b` is skipped to reach `tr#c` but is still wanted afterwards.
        let (_, before, after, _) = run(&["tr#b", "tr#c"], &["tr#c", "tr#b"]);
        assert_eq!(after, vec![before[1], before[0]]);
    }

    // ── 12-06 review: the sequences a look-ahead got wrong ──

    #[test]
    fn a_notice_that_goes_away_leaves_the_block_below_it_even_when_a_look_alike_follows() {
        // The look-ahead read `div` as inserted above the `p` and took the
        // trailing `p` for the vanished one: the live `div` was rebuilt.
        let (_, before, after, moves) = run(&["p", "div", "p"], &["div", "p"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![before[1], before[2]], "the block and the footer are the same nodes");
    }

    #[test]
    fn a_focused_input_below_a_vanished_hint_is_kept() {
        let (_, before, after, _) = run(&["p", "input", "p"], &["input", "p"]);
        assert_eq!(after, vec![before[1], before[2]]);
    }

    #[test]
    fn the_site_editors_notice_going_away_leaves_the_sites_and_the_editor() {
        let (_, before, after, moves) =
            run(&["h2", "p", "div", "button", "div", "div"], &["h2", "p", "button", "div", "div"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![before[0], before[1], before[3], before[4], before[5]]);
    }

    #[test]
    fn one_row_moved_to_the_end_is_one_move() {
        let (_, before, after, moves) =
            run(&["tr#a", "tr#b", "tr#c", "tr#d", "tr#e"], &["tr#b", "tr#c", "tr#d", "tr#e", "tr#a"]);
        assert_eq!(moves, 1, "the rows it passed stay put");
        assert_eq!(after, vec![before[1], before[2], before[3], before[4], before[0]]);
    }

    #[test]
    fn a_keyed_block_moved_above_an_unkeyed_input_moves_and_the_input_stays() {
        let (_, before, after, moves) = run(&["input", "div#k"], &["div#k", "input"]);
        assert_eq!(moves, 1);
        assert_eq!(after, vec![before[1], before[0]], "both are kept: the input was wanted later");
    }

    #[test]
    fn unkeyed_siblings_passed_over_by_a_keyed_move_are_kept() {
        let (_, before, after, _) = run(&["p", "input", "div#k"], &["div#k", "p", "input"]);
        assert_eq!(after, vec![before[2], before[0], before[1]]);
        let (_, before, after, _) = run(&["div#a", "input", "div#b"], &["div#b", "input", "div#a"]);
        assert_eq!(after, vec![before[2], before[1], before[0]]);
    }

    #[test]
    fn a_repeated_key_pairs_in_order() {
        let (_, before, after, moves) = run(&["li#x", "li#x", "li#y"], &["li#x", "li#y"]);
        assert_eq!(moves, 0);
        assert_eq!(after, vec![before[0], before[2]]);
    }

    #[test]
    fn a_keyed_twin_of_another_shape_is_replaced() {
        let (_, before, after, _) = run(&["div#k", "p"], &["span#k", "p"]);
        assert!(!before.contains(&after[0]));
        assert_eq!(after[1], before[1]);
    }

    #[test]
    fn a_long_list_that_differs_throughout_falls_back_to_position() {
        // Past the table's budget the unkeyed pairing is positional, and still
        // ends with the fresh shapes.
        let live: Vec<String> = (0..800).map(|i| if i % 2 == 0 { "p".into() } else { "div".into() }).collect();
        let fresh: Vec<String> = (0..800).map(|i| if i % 3 == 0 { "div".into() } else { "p".into() }).collect();
        let live: Vec<&str> = live.iter().map(String::as_str).collect();
        let fresh: Vec<&str> = fresh.iter().map(String::as_str).collect();
        let (_, _, _, moves) = run(&live, &fresh);
        assert_eq!(moves, 0, "a positional pairing never moves");
    }

    #[test]
    fn the_longest_increasing_run_is_found() {
        let mut r = longest_increasing(&[1, 2, 3, 4, 0]);
        r.sort();
        assert_eq!(r, vec![1, 2, 3, 4]);
        assert!(longest_increasing(&[]).is_empty());
        assert_eq!(longest_increasing(&[2, 0, 1]).len(), 2);
    }
}
