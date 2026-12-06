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
//! Each node owns its children. `main.rs` reads the page title and the visible text from
//! this tree.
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
//!
//! Visible text. Before the browser has CSS, `visible_text` shows a preview of the page text. It uses
//! two fixed lists: the elements that start a new line, and the elements that the reader does not see.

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
    /// The content of a comment. `visible_text` skips comments.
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

/// Elements that start a new line before and after their content, for example `<p>` and `<li>`.
///
/// The list follows the default styles of HTML. A real browser reads the CSS `display` property of
/// each element instead, so a page can change it.
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
];

/// Elements that the reader does not see, with all their content.
///
/// `<head>` holds data about the page, for example the title. `<script>` and `<style>` hold code.
/// `<template>` holds content that only scripts use.
const HIDDEN_TAGS: &[&str] = &["head", "script", "style", "template"];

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

    /// Adds all elements with the tag `tag` to `out`, in document order.
    ///
    /// For example, `main.rs` uses it to find all `<style>` elements.
    pub fn find_all<'a>(&'a self, tag: &str, out: &mut Vec<&'a Node>) {
        if self.tag() == Some(tag) {
            out.push(self);
        }
        for child in &self.children {
            child.find_all(tag, out);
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

    /// Returns the text that a reader sees, one line for each block. This is a simple preview of layout:
    /// - Each run of whitespace in text becomes one space. In `<pre>`, the whitespace stays as in the
    ///   source.
    /// - Block elements and `<br>` start a new line.
    /// - The text does not include hidden elements (`<head>`, `<script>`, `<style>`, `<template>`).
    ///
    /// For example, `<h1>Head</h1><p>One   two<br>three</p>` gives "Head\nOne two\nthree".
    pub fn visible_text(&self) -> String {
        let mut out = String::new();
        // The walk starts outside `<pre>`.
        self.collect_visible_text(&mut out, false);

        // Each block adds a line break before and after it, so the text has empty lines and spaces at
        // the ends of lines. Remove them.
        out.lines()
            .map(|line| line.trim_matches(is_html_whitespace))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Adds the visible text of this node and its descendants to `out`.
    ///
    /// `in_pre` is true inside a `<pre>` element. There, text keeps its spaces and line breaks.
    fn collect_visible_text(&self, out: &mut String, in_pre: bool) {
        match &self.kind {
            // Text in `<pre>` keeps all its whitespace, for example the indentation of code.
            NodeKind::Text(t) if in_pre => out.push_str(t),
            // Other text shows each run of whitespace as one space.
            NodeKind::Text(t) => out.push_str(&collapse_whitespace(t)),
            // Comments are not page text.
            NodeKind::Comment(_) => {}
            // The document has no text of its own. Its child is the `<html>` element.
            NodeKind::Document => {
                for child in &self.children {
                    child.collect_visible_text(out, in_pre);
                }
            }
            NodeKind::Element(e) => {
                let tag = e.tag.as_str();
                // Skip a hidden element and all its content.
                if HIDDEN_TAGS.contains(&tag) {
                    return;
                }
                // `<br>` is a line break. It has no content.
                if tag == "br" {
                    out.push('\n');
                    return;
                }
                // A block element starts on a new line, and the content after it starts on a new line too.
                let block = BLOCK_TAGS.contains(&tag);
                if block {
                    out.push('\n');
                }
                for child in &self.children {
                    // A `<pre>` element turns on `in_pre` for all its descendants.
                    child.collect_visible_text(out, in_pre || tag == "pre");
                }
                if block {
                    out.push('\n');
                }
            }
        }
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
fn collapse_whitespace(s: &str) -> String {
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
