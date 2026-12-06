//! Style: give each DOM node its computed style.
//!
//! ```text
//! DOM tree + stylesheets  --style-->  style tree (each node + its ComputedStyle)
//! ```
//!
//! The DOM tells what the page contains. The stylesheets tell how each part looks. The style
//! stage joins the two: for each DOM node, it finds the value of each CSS property. The window
//! text (`visible_text`) and `--dump-style` read only the style tree. They do not read CSS rules.
//!
//! For each element:
//! 1. Matching. Find the rules with a selector that matches the element.
//! 2. Cascade. When two declarations set the same property, one of them wins. In this step,
//!    the browser applies the declarations in source order, so the later one wins. The
//!    user-agent stylesheet comes first, so a page rule wins over a browser default.
//! 3. Computing. Turn the winning values into computed values (see `computed.rs`). In this
//!    step, the only property is `display`.
//!
//! Elements with `display: none` are not in the style tree. They take no space and show nothing.
//!
//! A real browser sorts the declarations by importance, origin, and specificity before it uses
//! the source order. It also shares computed styles between elements and styles again only the
//! elements that a change affects. This toy styles the full page one time, when it loads.

mod computed;
mod selector;

use crate::css::{self, Stylesheet};
use crate::html::{Element, Node, NodeKind, collapse_whitespace, is_html_whitespace};
pub use computed::{ComputedStyle, Display};
use computed::{Specified, compute};

/// Parses the built-in default stylesheet.
///
/// `include_str!` puts the text of `ua.css` into the program when it compiles.
pub fn user_agent_stylesheet() -> Stylesheet {
    css::parse(include_str!("ua.css"))
}

/// A DOM node with its computed style.
///
/// The style tree borrows the DOM: `node` points into the DOM tree. The lifetime `'a`
/// makes sure that the DOM lives as long as the style tree.
pub struct StyledNode<'a> {
    /// The DOM node (element, text, or document). Its DOM children also include the nodes
    /// that are not shown. Use `children` below.
    pub node: &'a Node,
    /// The computed value of each supported property.
    pub style: ComputedStyle,
    /// The styled children. A child with `display: none` or a comment is not here.
    pub children: Vec<StyledNode<'a>>,
}

/// Makes the style tree for `document`.
///
/// `sheets` lists the stylesheets in source order: the user-agent stylesheet first, then the
/// page CSS. A declaration in a later stylesheet wins.
pub fn style_tree<'a>(document: &'a Node, sheets: &[&Stylesheet]) -> StyledNode<'a> {
    // The document itself is not an element. It acts as a block with initial values.
    let root_style = ComputedStyle {
        display: Display::Block,
    };
    // The list of open elements, from the root to the parent of the current node.
    // Selector matching reads it for the descendant and child combinators.
    let mut ancestors = Vec::new();
    let children = document
        .children
        .iter()
        .filter_map(|child| build(child, &mut ancestors, sheets))
        .collect();
    StyledNode {
        node: document,
        style: root_style,
        children,
    }
}

/// Styles `node` and its subtree. Returns `None` if the node is not shown.
///
/// `ancestors` lists the ancestor elements. The function pushes `node` before it styles the
/// children, and pops it after.
fn build<'a>(
    node: &'a Node,
    ancestors: &mut Vec<&'a Element>,
    sheets: &[&Stylesheet],
) -> Option<StyledNode<'a>> {
    let element = match &node.kind {
        // Text has no style of its own. In this step it gets the initial values: `display: inline`.
        NodeKind::Text(_) => {
            return Some(StyledNode {
                node,
                style: ComputedStyle::default(),
                children: Vec::new(),
            });
        }
        NodeKind::Element(e) => e,
        // Comments show nothing. A document node cannot be inside another node.
        NodeKind::Comment(_) | NodeKind::Document => return None,
    };

    // Steps 1 and 2 (matching and cascade), then step 3 (computing).
    let specified = cascade(element, ancestors, sheets);
    let style = compute(&specified);
    // An element with `display: none` and all its descendants are not shown.
    if style.display == Display::None {
        return None;
    }

    // The element is an ancestor of its children while we style them.
    ancestors.push(element);
    let children = node
        .children
        .iter()
        .filter_map(|child| build(child, ancestors, sheets))
        .collect();
    ancestors.pop();

    Some(StyledNode {
        node,
        style,
        children,
    })
}

/// Finds the declarations that apply to `element` and returns the winning value of each
/// property. The declarations apply in source order, so a later one overwrites an earlier one.
fn cascade(element: &Element, ancestors: &[&Element], sheets: &[&Stylesheet]) -> Specified {
    let mut specified = Specified::new();
    // Read the stylesheets and their rules in source order.
    for sheet in sheets {
        for rule in &sheet.rules {
            // A rule applies when one of its selectors matches the element.
            if !rule
                .selectors
                .iter()
                .any(|s| selector::matches(s, element, ancestors))
            {
                continue;
            }
            for decl in &rule.declarations {
                // A later declaration of the same property replaces the earlier value.
                specified.insert(decl.name.clone(), decl.values.clone());
            }
        }
    }
    specified
}

impl StyledNode<'_> {
    /// Returns the text that a reader sees, one line for each block. This is a simple preview of
    /// layout:
    /// - Each run of whitespace in text becomes one space. In `<pre>`, the whitespace stays as in the
    ///   source.
    /// - Each `display: block` element and each `<br>` starts a new line.
    /// - Elements with `display: none` are not in the style tree, so their text is not here.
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

    /// Adds the visible text of this node and its styled descendants to `out`.
    ///
    /// `in_pre` is true inside a `<pre>` element. There, text keeps its spaces and line breaks.
    fn collect_visible_text(&self, out: &mut String, in_pre: bool) {
        match &self.node.kind {
            // Text in `<pre>` keeps all its whitespace, for example the indentation of code.
            NodeKind::Text(t) if in_pre => out.push_str(t),
            // Other text shows each run of whitespace as one space.
            NodeKind::Text(t) => out.push_str(&collapse_whitespace(t)),
            // `<br>` is a line break. It has no content.
            _ if self.node.tag() == Some("br") => out.push('\n'),
            _ => {
                // The computed `display` decides the line breaks, so page CSS can change them. A block
                // element starts on a new line, and the content after it starts on a new line too.
                let block = self.style.display == Display::Block;
                if block {
                    out.push('\n');
                }
                // A `<pre>` element turns on `in_pre` for all its descendants.
                let in_pre = in_pre || self.node.tag() == Some("pre");
                for child in &self.children {
                    child.collect_visible_text(out, in_pre);
                }
                if block {
                    out.push('\n');
                }
            }
        }
    }

    /// Returns the tree as indented text. Each element shows its `display` value.
    /// `--dump-style` uses this.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(&mut out, 0);
        out
    }

    /// Writes this node and its subtree to `out`, with two spaces of indent for each level
    /// of `depth`.
    fn dump_into(&self, out: &mut String, depth: usize) {
        out.push_str(&"  ".repeat(depth));
        match &self.node.kind {
            NodeKind::Document => out.push_str("#document"),
            NodeKind::Text(t) => {
                // Show at most 50 characters of the text, with "..." when it is longer.
                let t = collapse_whitespace(t);
                let short: String = t.chars().take(50).collect();
                let more = if t.chars().count() > 50 { "..." } else { "" };
                out.push_str(&format!("{short:?}{more}"));
            }
            NodeKind::Element(e) => out.push_str(&format!("<{}>  {}", e.tag, summary(&self.style))),
            NodeKind::Comment(_) => {}
        }
        out.push('\n');
        for child in &self.children {
            child.dump_into(out, depth + 1);
        }
    }
}

/// Returns the `display` value as CSS text, for example "display: block".
fn summary(s: &ComputedStyle) -> String {
    let display = match s.display {
        Display::Block => "block",
        Display::Inline => "inline",
        Display::None => "none",
    };
    format!("display: {display}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses `html`, styles it with the user-agent sheet and `author_css`, and calls `check`.
    fn with_tree(html: &str, author_css: &str, check: impl FnOnce(&StyledNode)) {
        let document = crate::html::parse(html);
        let ua = user_agent_stylesheet();
        let author = css::parse(author_css);
        let tree = style_tree(&document, &[&ua, &author]);
        check(&tree);
    }

    /// Returns the style of the first element with the id `id`.
    fn by_id<'t>(node: &'t StyledNode, id: &str) -> Option<&'t ComputedStyle> {
        if let NodeKind::Element(e) = &node.node.kind
            && e.id() == Some(id)
        {
            return Some(&node.style);
        }
        node.children.iter().find_map(|c| by_id(c, id))
    }

    // For two rules with the same selector, the later rule wins.
    #[test]
    fn later_rule_wins() {
        with_tree(
            "<p id=x>t",
            "p { display: block } p { display: inline }",
            |t| assert_eq!(by_id(t, "x").unwrap().display, Display::Inline),
        );
    }

    // The page rules come after the user-agent rules, so a page rule wins over a browser default.
    #[test]
    fn author_rules_come_after_user_agent_rules() {
        with_tree("<div id=x>t", "div { display: inline }", |t| {
            assert_eq!(by_id(t, "x").unwrap().display, Display::Inline)
        });
    }

    // `display: none` removes the element from the style tree.
    #[test]
    fn display_none_removes_nodes() {
        with_tree(
            "<p id=a>a</p><p id=b class=gone>b</p>",
            ".gone { display: none }",
            |t| {
                assert!(by_id(t, "a").is_some());
                assert!(by_id(t, "b").is_none());
            },
        );
    }

    // The visible text follows the computed `display`: a page rule that makes a `<span>` a block
    // puts its text on a new line.
    #[test]
    fn visible_text_uses_display() {
        let html = "<title>T</title><style>p{}</style>\
                    <h1>Head</h1><p>One   two\nthree<br>four</p><ul><li>a<li>b</ul>\
                    <span>x</span><span class=b>y</span><pre>  keep\n  lines</pre>";
        with_tree(html, ".b { display: block }", |t| {
            assert_eq!(
                t.visible_text(),
                "Head\nOne two three\nfour\na\nb\nx\ny\nkeep\nlines"
            )
        });
    }
}
