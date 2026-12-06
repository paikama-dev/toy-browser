//! The DOM (Document Object Model): the tree that HTML parsing makes.
//!
//! ```text
//! <html><body><p>Hi <b>there</b></p></body></html>
//!
//! #document
//!   <html>
//!     <head>
//!     <body>
//!       <p>
//!         "Hi "
//!         <b>
//!           "there"
//! ```
//!
//! Each node owns its children. Later stages (style, layout) walk this tree.
//!
//! Nodes and elements. Each item in the tree is a node. A node has a kind and a list of children. An
//! element is one kind of node: it has a tag name and attributes, for example `<p class="x">`. Text and
//! comments are other kinds of node. They come from the text between tags and from `<!-- -->`.
//!
//! In a real browser the DOM is also the API that JavaScript uses to read and change the page. Each node
//! has links to its parent and siblings, and scripts can add or remove nodes at any time. This toy has no
//! scripts, so the tree never changes after parsing, and a node has no link to its parent.
//!
//! Whitespace collapsing. HTML text keeps the spaces and line breaks of the source. CSS normally shows
//! each run of whitespace as one space. `collapse_whitespace` does this change.

use super::tokenizer::is_html_whitespace;

/// One node of the DOM tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// What the node is: the document, an element, text, or a comment.
    pub kind: NodeKind,
    /// The child nodes in document order. Only the document and elements have children.
    pub children: Vec<Node>,
}

/// The kinds of DOM node.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// The root of the tree. Its child is the `<html>` element.
    Document,
    /// An element, for example `<p>` or `<a href="/">`.
    Element(Element),
    /// Text content, with character references already decoded. Whitespace is as in the source.
    Text(String),
    /// The content of a comment. Layout and paint ignore comments.
    Comment(String),
}

/// The data of an element node: its tag name and its attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// Tag name in lowercase, for example "p".
    pub tag: String,
    /// Attributes in source order. Names are in lowercase.
    pub attributes: Vec<(String, String)>,
}

impl Element {
    /// Returns the value of the attribute `name`.
    ///
    /// `name` must be in lowercase. Returns `None` if the element does not have the attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        // A linear search is fast enough, because an element has only a few attributes.
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Returns the value of the `id` attribute. CSS `#name` selectors match it.
    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    /// The `class` attribute is a list of names with whitespace between them.
    ///
    /// Returns true if `class` is one of the names. CSS `.name` selectors use this. The comparison is
    /// case-sensitive.
    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class")
            .is_some_and(|list| list.split(is_html_whitespace).any(|c| c == class))
    }
}

impl Node {
    /// Makes an element node with no children.
    pub fn element(tag: &str, attributes: Vec<(String, String)>) -> Node {
        Node {
            kind: NodeKind::Element(Element {
                tag: tag.to_string(),
                attributes,
            }),
            children: Vec::new(),
        }
    }

    /// Makes a text node.
    pub fn text(s: String) -> Node {
        Node {
            kind: NodeKind::Text(s),
            children: Vec::new(),
        }
    }

    /// Makes a comment node.
    pub fn comment(s: String) -> Node {
        Node {
            kind: NodeKind::Comment(s),
            children: Vec::new(),
        }
    }

    /// Returns the tag name if this node is an element.
    pub fn tag(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Element(e) => Some(&e.tag),
            _ => None,
        }
    }

    /// Returns the value of the attribute `name` if this node is an element.
    pub fn attr(&self, name: &str) -> Option<&str> {
        match &self.kind {
            NodeKind::Element(e) => e.attr(name),
            _ => None,
        }
    }

    /// Returns the first element with the tag `tag`, in document order.
    ///
    /// Document order is depth-first: a node comes before its children, and its children come before
    /// its next sibling. This is the order of the start tags in the source.
    pub fn find(&self, tag: &str) -> Option<&Node> {
        if self.tag() == Some(tag) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(tag))
    }

    /// Adds all elements with a tag in `tags` to `out`, in document order.
    ///
    /// For example, `page.rs` uses it to find all `<style>` and `<link>` elements.
    pub fn find_all<'a>(&'a self, tags: &[&str], out: &mut Vec<&'a Node>) {
        if self.tag().is_some_and(|t| tags.contains(&t)) {
            out.push(self);
        }
        for child in &self.children {
            child.find_all(tags, out);
        }
    }

    /// Returns the text in this node and all its descendants, joined.
    ///
    /// Comments do not count as text. For example, `<p>a<b>b</b><!--x--></p>` gives "ab".
    pub fn text_content(&self) -> String {
        match &self.kind {
            NodeKind::Text(t) => t.clone(),
            NodeKind::Comment(_) => String::new(),
            _ => self.children.iter().map(Node::text_content).collect(),
        }
    }

    /// Returns the text of `<title>`, with whitespace collapsed.
    ///
    /// Returns `None` if the document has no `<title>`, or if the title has only whitespace.
    pub fn title(&self) -> Option<String> {
        let title = collapse_whitespace(&self.find("title")?.text_content());
        let title = title.trim();
        (!title.is_empty()).then(|| title.to_string())
    }

    /// Returns the tree as indented text, one node on each line.
    ///
    /// Each level of depth adds two spaces. The tests and the `--dump-dom` output use this form.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(&mut out, 0);
        out
    }

    /// Writes this node at indent level `depth` to `out`, then writes its children one level deeper.
    fn dump_into(&self, out: &mut String, depth: usize) {
        out.push_str(&"  ".repeat(depth));
        match &self.kind {
            NodeKind::Document => out.push_str("#document"),
            // An element shows as its start tag. `{value:?}` adds quotes around each attribute value.
            NodeKind::Element(e) => {
                out.push('<');
                out.push_str(&e.tag);
                for (name, value) in &e.attributes {
                    out.push_str(&format!(" {name}={value:?}"));
                }
                out.push('>');
            }
            // `{:?}` shows whitespace as escapes, for example "\n  ". Then whitespace-only text is visible.
            NodeKind::Text(t) => out.push_str(&format!("{t:?}")),
            NodeKind::Comment(c) => out.push_str(&format!("<!--{c}-->")),
        }
        out.push('\n');
        for child in &self.children {
            child.dump_into(out, depth + 1);
        }
    }
}

/// Replaces each run of HTML whitespace with one space.
///
/// This is the CSS rule `white-space: normal`: line breaks and tabs are spaces, and spaces that follow a
/// space do not show. For example, " a \n\t b" gives " a b". U+00A0 (`&nbsp;`) is not HTML whitespace,
/// so it stays. The function does not trim the ends. The caller decides about the space at each end.
pub fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // True when the last character added to `out` was a space from a whitespace run.
    let mut in_space = false;
    for c in s.chars() {
        if is_html_whitespace(c) {
            // Add one space at the start of a run. Drop the other whitespace in the run.
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Runs of HTML whitespace become one space, but U+00A0 stays. A no-break space must not collapse.
    #[test]
    fn collapses_html_whitespace_only() {
        assert_eq!(
            collapse_whitespace(" a \n\t b\u{A0}\u{A0}c "),
            " a b\u{A0}\u{A0}c "
        );
    }
}
