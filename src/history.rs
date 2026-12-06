//! Session history: the list of visited URLs, for the back and forward buttons.
//!
//! ```text
//! visit A, visit B, visit C     [A, B, C]   current: C
//! back                          [A, B, C]   current: B
//! visit D                       [A, B, D]   current: D   (C is removed)
//! ```
//!
//! Each tab of a browser has one session history. It is a list of entries and an index that
//! points to the current entry. "Back" and "forward" move the index. They do not change the list.
//!
//! A new visit after "back" removes the forward entries. All browsers do this. The history is
//! a line, not a tree: after you go to D from B, the entry C has no place in the line.
//!
//! A redirect changes the URL of the current entry. It does not add an entry. If it added an
//! entry, "back" would go to the old URL, and the server would send the redirect again.
//!
//! A real browser stores more in each entry: the scroll position, the form data, the page
//! title, and sometimes the full page in memory (the "back/forward cache"). This toy stores
//! only the URL, so "back" loads the page again from the network.

use crate::url::Url;

/// The session history of one browser window.
///
/// `Default` gives an empty history. The browser adds the first entry when it loads the
/// start page.
#[derive(Debug, Default)]
pub struct History {
    /// The visited URLs, from the oldest to the newest.
    entries: Vec<Url>,
    /// The index of the current entry. Not used when `entries` is empty.
    current: usize,
}

impl History {
    /// Adds `url` after the current entry, and removes the forward entries.
    ///
    /// The browser calls this for a new navigation: a link click or an address bar entry.
    pub fn visit(&mut self, url: Url) {
        // Keep the entries up to and including the current one. This removes the forward
        // entries. On an empty history, `truncate(1)` does nothing.
        self.entries.truncate(self.current + 1);
        self.entries.push(url);
        // The new entry is the last one, and it becomes the current entry.
        self.current = self.entries.len() - 1;
    }

    /// Changes the URL of the current entry, for example after a redirect.
    ///
    /// On an empty history this does nothing.
    pub fn replace_current(&mut self, url: Url) {
        if let Some(entry) = self.entries.get_mut(self.current) {
            *entry = url;
        }
    }

    /// Returns true if an entry comes before the current one. The chrome shows the back
    /// button as gray when this is false.
    pub fn can_go_back(&self) -> bool {
        self.current > 0
    }

    /// Returns true if an entry comes after the current one. Only "back" makes forward entries.
    pub fn can_go_forward(&self) -> bool {
        self.current + 1 < self.entries.len()
    }

    /// Moves to the previous entry and returns its URL.
    ///
    /// Returns `None`, and does not move, if the current entry is the first.
    pub fn back(&mut self) -> Option<Url> {
        if !self.can_go_back() {
            return None;
        }
        self.current -= 1;
        Some(self.entries[self.current].clone())
    }

    /// Moves to the next entry and returns its URL.
    ///
    /// Returns `None`, and does not move, if the current entry is the last.
    pub fn forward(&mut self) -> Option<Url> {
        if !self.can_go_forward() {
            return None;
        }
        self.current += 1;
        Some(self.entries[self.current].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a test URL on the host `test` with the path `path`, for example "/a".
    fn url(path: &str) -> Url {
        Url::parse(&format!("http://test{path}")).unwrap()
    }

    // Back and forward move through the list, and stop at each end.
    #[test]
    fn back_and_forward() {
        let mut h = History::default();
        assert!(!h.can_go_back() && !h.can_go_forward());
        h.visit(url("/a"));
        h.visit(url("/b"));
        h.visit(url("/c"));
        assert_eq!(h.back(), Some(url("/b")));
        assert_eq!(h.back(), Some(url("/a")));
        assert_eq!(h.back(), None);
        assert_eq!(h.forward(), Some(url("/b")));
        assert!(h.can_go_forward());
    }

    // A new visit after "back" removes the forward entries, as in all browsers.
    #[test]
    fn visit_after_back_removes_forward_entries() {
        let mut h = History::default();
        h.visit(url("/a"));
        h.visit(url("/b"));
        h.visit(url("/c"));
        h.back();
        h.visit(url("/d"));
        assert!(!h.can_go_forward());
        assert_eq!(h.back(), Some(url("/b")));
    }

    // A redirect replaces the URL of the entry, so "forward" goes to the final URL.
    #[test]
    fn replace_current_after_redirect() {
        let mut h = History::default();
        h.visit(url("/a"));
        h.visit(url("/old"));
        h.replace_current(url("/new"));
        h.back();
        assert_eq!(h.forward(), Some(url("/new")));
    }
}
