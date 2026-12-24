//! ⭐ **A long list, drawn a page at a time** — one rule for every window, where each window had
//! been deciding it on its own.
//!
//! The operator, 12-21: *"almost anything that's not paged needs to be paged"*. The first instance
//! was a build output's file list (`B-413`: *"hundreds and hundreds of files … the window
//! overloads"*). This is that instance's rule, moved here so the next list uses it and does not
//! write it again:
//!
//! - **[`PAGE`] rows are drawn at first, and [`PAGE`] more on each *More*.** The rows not drawn are
//!   **counted on the control**, so a list cut short never looks like the whole list (`AP83`).
//! - **A cap is held per list, by a name the window picks** (an output's name, a folder's path), so
//!   two lists in one window page apart. The window keeps a [`Pages`] in its model state, the
//!   state it already redraws from, so a teardown (`?morph=0`) keeps the cap too.
//! - **Revealing more is free.** The rows are already in hand. A cap here is a READING cap, not a
//!   fetch cap: a list that is fetched in pages (Files' `LEVEL_PAGE`, the feed's gather) keeps its
//!   own.
//!
//! The control is `components::more` (the Feed's *"More ▾ (n)"*, `contentsite.more`).

use std::collections::BTreeMap;

/// How many rows of a list are drawn at first, and how many more each *More* draws.
pub const PAGE: usize = 50;

/// How many rows each list in one window draws, by the list's name: [`PAGE`] until *More*.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pages(BTreeMap<String, usize>);

impl Pages {
    /// Of `total` rows in the list `list`: how many are drawn, and how many are not (the count
    /// *More* says; `0` means no *More*).
    pub fn page(&self, list: &str, total: usize) -> (usize, usize) {
        let drawn = total.min(self.0.get(list).copied().unwrap_or(PAGE));
        (drawn, total - drawn)
    }

    /// *More* on the list `list`: one more page of it.
    pub fn more(&mut self, list: &str) {
        *self.0.entry(list.to_string()).or_insert(PAGE) += PAGE;
    }

    /// The list `list` back to its first page, for when it is replaced (another comparison).
    pub fn forget(&mut self, list: &str) {
        self.0.remove(list);
    }

    /// Every list back to its first page, for when what the window lists is replaced (another
    /// repository, another version).
    pub fn reset(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long list is drawn a page at a time and counts what it left out. A short one is drawn
    /// whole, with no *More*. Two lists in one window page apart.
    #[test]
    fn a_long_list_is_paged_counts_what_it_left_out_and_pages_apart_from_its_neighbour() {
        let mut p = Pages::default();
        assert_eq!(p.page("a", 812), (PAGE, 812 - PAGE));
        assert_eq!(p.page("a", 3), (3, 0), "a short list is drawn whole");
        p.more("a");
        assert_eq!(p.page("a", 812), (PAGE * 2, 812 - PAGE * 2));
        assert_eq!(p.page("b", 812), (PAGE, 812 - PAGE), "More on one list paged another");
        for _ in 0..100 {
            p.more("a");
        }
        assert_eq!(p.page("a", 812), (812, 0), "every row drawn, and no More");
        p.more("b");
        p.forget("b");
        assert_eq!(p.page("b", 812), (PAGE, 812 - PAGE));
        p.reset();
        assert_eq!(p.page("a", 812), (PAGE, 812 - PAGE));
    }
}
