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
//! 2. Cascade. Sort their declarations. When two declarations set the same
//!    property, the one that sorts later wins. The sort key is, in order:
//!    - `!important`: an important declaration wins over a normal one.
//!    - origin: page CSS (author) wins over browser defaults (user agent), and
//!      the `style` attribute wins over both.
//!    - specificity: `#id` wins over `.class`, which wins over `tag`.
//!    - source order: a later declaration wins.
//! 3. Computing. Turn the winning values into computed values (see `computed.rs`). In this
//!    step, the only property is `display`.
//!
//! An "origin" is the source of a stylesheet. The user agent (the browser) has a default
//! stylesheet, `ua.css`. The author (the page) has `<style>` elements and `style` attributes.
//! The author origin wins, so a page can change every browser default.
//!
//! "Specificity" measures how exact a selector is. It is three numbers: the count of ids, the
//! count of classes, and the count of tags. `p.intro` is (0,1,1) and `#main` is (1,0,0).
//! The numbers compare from left to right, so one id wins over any count of classes.
//!
//! The `hidden` attribute. An element with `hidden` gets `display: none` at the user-agent
//! origin, so a page rule can show the element again.
//!
//! Elements with `display: none` are not in the style tree. They take no space and show nothing.
//!
//! A real browser does the same steps, but it shares computed styles between elements and
//! styles again only the elements that a change affects. It also supports more origins (user
//! stylesheets, animations), cascade layers, and custom properties (`--x`). This toy styles
//! the full page one time, when it loads.

mod computed;
mod selector;

use std::sync::LazyLock;

use crate::css::{self, Declaration, Selector, Specificity, Stylesheet, Value};
use crate::html::{Element, Node, NodeKind, collapse_whitespace, is_html_whitespace};
pub use computed::{ComputedStyle, Display};
use computed::{Specified, compute};

/// Where a stylesheet comes from. A later origin wins.
///
/// The derived `Ord` uses the order of the variants, so `UserAgent < Author < Inline`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// The browser defaults (`ua.css`).
    UserAgent,
    /// The page: `<style>` elements.
    Author,
    /// The `style` attribute of an element.
    Inline,
}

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

/// Makes the style tree for `document`. `sheets` lists each stylesheet with its origin.
///
/// The order of `sheets` is the source order: for equal specificity, a later stylesheet wins.
pub fn style_tree<'a>(document: &'a Node, sheets: &[(Origin, &Stylesheet)]) -> StyledNode<'a> {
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
    sheets: &[(Origin, &Stylesheet)],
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

/// The sort key of a matched declaration: important, origin, specificity, then source
/// order (stylesheet, rule, declaration). The declaration with the highest key wins.
///
/// Rust compares tuples from the first field to the last, which gives the cascade order.
///
/// The specification also reverses the origin order for `!important`, so that an
/// important user-agent rule wins over an important author rule. We do not do that.
type CascadeKey = (bool, Origin, Specificity, usize, usize, usize);

/// The `hidden` attribute acts like the user-agent rule `[hidden] { display: none }`.
///
/// Our CSS parser has no attribute selectors, so this declaration takes the place of the rule.
static HIDDEN: LazyLock<Declaration> = LazyLock::new(|| Declaration {
    name: "display".to_string(),
    values: vec![Value::Keyword("none".to_string())],
    important: false,
});

/// Finds the declarations that apply to `element`, sorts them, and returns the winning
/// value of each property.
///
/// `ancestors` lists the ancestor elements from the root to the parent. `sheets` lists the
/// stylesheets in source order.
fn cascade(
    element: &Element,
    ancestors: &[&Element],
    sheets: &[(Origin, &Stylesheet)],
) -> Specified {
    // The `style` attribute holds declarations without a selector: `style="color: red"`.
    let inline = element
        .attr("style")
        .map(css::parse_declarations)
        .unwrap_or_default();
    let mut matched: Vec<(CascadeKey, &Declaration)> = Vec::new();

    if element.attr("hidden").is_some() {
        // Specificity (0,1,0): an attribute selector counts like a class.
        matched.push(((false, Origin::UserAgent, (0, 1, 0), 0, 0, 0), &HIDDEN));
    }

    for (sheet_index, (origin, sheet)) in sheets.iter().enumerate() {
        for (rule_index, rule) in sheet.rules.iter().enumerate() {
            // If more than one selector of the rule matches, the most specific one counts.
            let best = rule
                .selectors
                .iter()
                .filter(|s| selector::matches(s, element, ancestors))
                .map(Selector::specificity)
                .max();
            // No selector matched: the rule does not apply to this element.
            let Some(specificity) = best else { continue };
            for (i, decl) in rule.declarations.iter().enumerate() {
                let key = (
                    decl.important,
                    *origin,
                    specificity,
                    sheet_index,
                    rule_index,
                    i,
                );
                matched.push((key, decl));
            }
        }
    }

    // Inline style has its own origin, above the author origin, so it wins over every
    // normal page rule. An important page rule still wins, because `important` sorts first.
    for (i, decl) in inline.iter().enumerate() {
        matched.push(((decl.important, Origin::Inline, (0, 0, 0), 0, 0, i), decl));
    }

    // Apply the declarations from the lowest key to the highest. A later one overwrites an earlier one.
    matched.sort_by_key(|(key, _)| *key);
    let mut specified = Specified::new();
    for (_, decl) in matched {
        specified.insert(decl.name.clone(), decl.values.clone());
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
        let tree = style_tree(
            &document,
            &[(Origin::UserAgent, &ua), (Origin::Author, &author)],
        );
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

    // A more specific selector wins even when a less specific rule comes later.
    #[test]
    fn specificity_beats_source_order() {
        with_tree(
            "<p id=x class=c>t",
            "p.c { display: block } p { display: inline }",
            |t| assert_eq!(by_id(t, "x").unwrap().display, Display::Block),
        );
    }

    // For equal specificity, the later rule wins.
    #[test]
    fn later_rule_wins_on_equal_specificity() {
        with_tree(
            "<p id=x>t",
            "p { display: block } p { display: inline }",
            |t| assert_eq!(by_id(t, "x").unwrap().display, Display::Inline),
        );
    }

    // Inline style wins over normal rules, and `!important` wins over inline style.
    #[test]
    fn important_and_inline_style() {
        // Inline style wins over an id selector.
        with_tree(
            "<p id=x style='display: block'>t",
            "#x { display: inline }",
            |t| assert_eq!(by_id(t, "x").unwrap().display, Display::Block),
        );
        // An important author declaration wins over inline style.
        with_tree(
            "<p id=x style='display: inline'>t",
            "p { display: block !important }",
            |t| assert_eq!(by_id(t, "x").unwrap().display, Display::Block),
        );
    }

    // The author origin wins over the user-agent origin, so a page can change defaults.
    #[test]
    fn author_beats_user_agent() {
        // ua.css gives `<div>` the value `display: block`. The page gives `inline`.
        with_tree("<div id=x>t", "div { display: inline }", |t| {
            assert_eq!(by_id(t, "x").unwrap().display, Display::Inline)
        });
    }

    // `display: none` and the `hidden` attribute remove the element from the style tree.
    #[test]
    fn display_none_and_hidden_remove_nodes() {
        with_tree(
            "<p id=a>a</p><p id=b class=gone>b</p><p id=c hidden>c</p>",
            ".gone { display: none }",
            |t| {
                assert!(by_id(t, "a").is_some());
                assert!(by_id(t, "b").is_none());
                assert!(by_id(t, "c").is_none());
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
