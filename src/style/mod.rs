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
//! 3. Computing. Turn the winning values into values that layout can use, and
//!    take inherited properties from the parent (see `computed.rs`).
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
pub use computed::{ComputedStyle, Display, Length};
use computed::{SIDES, Specified, compute, expand};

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
        ..ComputedStyle::default()
    };
    // The list of open elements, from the root to the parent of the current node.
    // Selector matching reads it for the descendant and child combinators.
    let mut ancestors = Vec::new();
    let children = document
        .children
        .iter()
        .filter_map(|child| build(child, &root_style, &mut ancestors, sheets))
        .collect();
    StyledNode {
        node: document,
        style: root_style,
        children,
    }
}

/// Styles `node` and its subtree. Returns `None` if the node is not shown.
///
/// `parent` is the computed style of the parent, for inheritance. `ancestors` lists the
/// ancestor elements; the function pushes `node` before it styles the children, and pops it after.
fn build<'a>(
    node: &'a Node,
    parent: &ComputedStyle,
    ancestors: &mut Vec<&'a Element>,
    sheets: &[(Origin, &Stylesheet)],
) -> Option<StyledNode<'a>> {
    let element = match &node.kind {
        // Text has no style of its own. It inherits from its parent element.
        NodeKind::Text(_) => {
            return Some(StyledNode {
                node,
                style: ComputedStyle::inherit(parent),
                children: Vec::new(),
            });
        }
        NodeKind::Element(e) => e,
        // Comments show nothing. A document node cannot be inside another node.
        NodeKind::Comment(_) | NodeKind::Document => return None,
    };

    // Steps 1 and 2 (matching and cascade), then step 3 (computing).
    let specified = cascade(element, ancestors, sheets);
    let style = compute(&specified, parent);
    // An element with `display: none` and all its descendants are not shown.
    if style.display == Display::None {
        return None;
    }

    // The element is an ancestor of its children while we style them.
    ancestors.push(element);
    let children = node
        .children
        .iter()
        .filter_map(|child| build(child, &style, ancestors, sheets))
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
        // `expand` turns a shorthand into longhands, and drops a declaration that is not
        // valid. So a later longhand overwrites one part of an earlier shorthand.
        for (name, values) in expand(decl) {
            specified.insert(name, values);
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
        self.collect_visible_text(&mut out);
        // Each block adds a line break before and after it, so the text has empty lines and spaces at
        // the ends of lines. Remove them.
        out.lines()
            .map(|line| line.trim_matches(is_html_whitespace))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Adds the visible text of this node and its styled descendants to `out`.
    fn collect_visible_text(&self, out: &mut String) {
        match &self.node.kind {
            // With `white-space: pre`, text keeps all its whitespace, for example the indentation of
            // code. ua.css sets it on `<pre>`, and the text inherits it.
            NodeKind::Text(t) if self.style.pre => out.push_str(t),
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
                for child in &self.children {
                    child.collect_visible_text(out);
                }
                if block {
                    out.push('\n');
                }
            }
        }
    }

    /// Returns the tree as indented text. Each element shows the properties that do not
    /// have their initial value. `--dump-style` uses this.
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

/// Lists `display` and the properties that do not have their initial value.
///
/// Returns CSS-like text, for example "display: block; margin: 8px".
fn summary(s: &ComputedStyle) -> String {
    let initial = ComputedStyle::default();
    let display = match s.display {
        Display::Block => "block",
        Display::Inline => "inline",
        Display::None => "none",
    };
    let mut parts = vec![format!("display: {display}")];
    if s.font_size != initial.font_size {
        parts.push(format!("font-size: {}px", round2(s.font_size)));
    }
    if s.color != initial.color {
        parts.push(format!("color: {}", s.color));
    }
    if s.bold {
        parts.push("font-weight: bold".into());
    }
    if s.italic {
        parts.push("font-style: italic".into());
    }
    if s.underline {
        parts.push("text-decoration: underline".into());
    }
    if s.pre {
        parts.push("white-space: pre".into());
    }
    if s.text_align != initial.text_align {
        parts.push(format!("text-align: {:?}", s.text_align).to_lowercase());
    }
    if s.background_color != initial.background_color {
        parts.push(format!("background-color: {}", s.background_color));
    }
    if s.margin != initial.margin {
        parts.push(format!(
            "margin: {}",
            sides(&s.margin.map(|l| l.to_string()))
        ));
    }
    if s.padding != initial.padding {
        parts.push(format!(
            "padding: {}",
            sides(&s.padding.map(|l| l.to_string()))
        ));
    }
    // The border color has an effect only when a border has a width, so show them together.
    if s.border_width != initial.border_width {
        let widths = s.border_width.map(|w| format!("{}px", round2(w)));
        parts.push(format!("border-width: {}", sides(&widths)));
        parts.push(format!(
            "border-color: {}",
            sides(&s.border_color.map(|c| c.to_string()))
        ));
    }
    for (name, value, initial) in [
        ("width", s.width, initial.width),
        ("height", s.height, initial.height),
        ("max-width", s.max_width, initial.max_width),
    ] {
        if value != initial {
            parts.push(format!("{name}: {value}"));
        }
    }
    parts.join("; ")
}

/// Shows 4 side values in the short CSS form: "8px" if all are the same.
///
/// Otherwise shows all 4 values in `SIDES` order: "1px 2px 3px 4px".
fn sides(values: &[String; 4]) -> String {
    if values.iter().all(|v| *v == values[0]) {
        values[0].clone()
    } else {
        debug_assert_eq!(SIDES.len(), values.len());
        values.join(" ")
    }
}

/// Rounds `x` to 2 decimal places, so the dump shows "21.44px" and not "21.440001px".
fn round2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

/// Shows a length in CSS syntax: "auto", "8px", or "50%".
impl std::fmt::Display for Length {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Length::Auto => write!(f, "auto"),
            Length::Px(px) => write!(f, "{}px", round2(*px)),
            Length::Percent(p) => write!(f, "{p}%"),
        }
    }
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

    /// The color red, opaque, for comparisons.
    fn red() -> css::Color {
        css::Color {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        }
    }

    // A more specific selector wins even when a less specific rule comes later.
    #[test]
    fn specificity_beats_source_order() {
        with_tree(
            "<p id=x class=c>t",
            "p.c { color: red } p { color: blue }",
            |t| assert_eq!(by_id(t, "x").unwrap().color, red()),
        );
    }

    // For equal specificity, the later rule wins.
    #[test]
    fn later_rule_wins_on_equal_specificity() {
        with_tree("<p id=x>t", "p { color: blue } p { color: red }", |t| {
            assert_eq!(by_id(t, "x").unwrap().color, red())
        });
    }

    // Inline style wins over normal rules, and `!important` wins over inline style.
    #[test]
    fn important_and_inline_style() {
        // Inline style wins over an id selector.
        with_tree("<p id=x style='color: red'>t", "#x { color: blue }", |t| {
            assert_eq!(by_id(t, "x").unwrap().color, red())
        });
        // An important author declaration wins over inline style.
        with_tree(
            "<p id=x style='color: blue'>t",
            "p { color: red !important }",
            |t| assert_eq!(by_id(t, "x").unwrap().color, red()),
        );
    }

    // The author origin wins over the user-agent origin, so a page can change defaults.
    #[test]
    fn author_beats_user_agent() {
        // ua.css gives h1 `font-size: 2em`. The page gives 10px.
        with_tree("<h1 id=x>t", "h1 { font-size: 10px }", |t| {
            assert_eq!(by_id(t, "x").unwrap().font_size, 10.0)
        });
    }

    // Inherited properties pass to children, other properties do not, and `em` uses the
    // correct font size.
    #[test]
    fn inheritance_and_em() {
        with_tree(
            "<div id=d><h1 id=h><span id=s>t</span></h1></div>",
            "div { color: red; margin: 5px }",
            |t| {
                let h = by_id(t, "h").unwrap();
                let s = by_id(t, "s").unwrap();
                assert_eq!(s.color, red()); // color is inherited from <div>.
                assert_eq!(s.margin[0], Length::Px(0.0)); // margin is not inherited.
                assert_eq!(h.font_size, 32.0); // 2em of 16px.
                assert!(s.bold); // font-weight is inherited from <h1>.
                assert_eq!(h.margin[0], Length::Px(32.0 * 0.67)); // em uses the element's own font size.
            },
        );
    }

    // `inherit` gives the parent value, not the user-agent value (blue for links).
    #[test]
    fn inherit_keyword_keeps_parent_value() {
        with_tree(
            "<p id=p><a id=a href=x>t</a></p>",
            "p { color: red } a { color: inherit }",
            |t| assert_eq!(by_id(t, "a").unwrap().color, red()),
        );
    }

    // `margin`, `padding`, and `border` expand to the correct sides, and a later longhand
    // overwrites one side.
    #[test]
    fn shorthands() {
        with_tree(
            "<div id=x>t</div>",
            "div { margin: 1px 2px 3px; padding: 4% 0; border: 2px solid red; border-left: none }",
            |t| {
                let x = by_id(t, "x").unwrap();
                assert_eq!(
                    x.margin,
                    [
                        Length::Px(1.0),
                        Length::Px(2.0),
                        Length::Px(3.0),
                        Length::Px(2.0)
                    ]
                );
                assert_eq!(x.padding[0], Length::Percent(4.0));
                assert_eq!(x.border_width, [2.0, 2.0, 2.0, 0.0]);
                assert_eq!(x.border_color[0], red());
            },
        );
    }

    // A border without a color uses `currentcolor`: the text color.
    #[test]
    fn border_color_defaults_to_text_color() {
        with_tree(
            "<div id=x>t</div>",
            "div { color: red; border: 1px solid }",
            |t| assert_eq!(by_id(t, "x").unwrap().border_color[2], red()),
        );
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

    // A negative size is dropped, so the earlier value stays.
    #[test]
    fn negative_sizes_are_not_valid() {
        with_tree(
            "<div id=a style='width:-50px; padding-right:-4px; border: -2px solid'>x</div>",
            "div { width: 10px; padding: 1px; border: 1px solid }",
            |t| {
                let a = by_id(t, "a").unwrap();
                assert_eq!(a.width, Length::Px(10.0));
                assert_eq!(a.padding[1], Length::Px(1.0));
                assert_eq!(a.border_width[0], 1.0);
            },
        );
    }

    // `background` without a color resets the color to transparent.
    #[test]
    fn background_shorthand_without_color_is_transparent() {
        with_tree(
            "<div id=a class=x>x</div>",
            "div { background: red } div.x { background: none }",
            |t| {
                assert_eq!(
                    by_id(t, "a").unwrap().background_color,
                    computed::TRANSPARENT
                )
            },
        );
    }

    // A value of the wrong type is dropped, so the earlier valid value stays.
    #[test]
    fn value_of_the_wrong_type_is_not_valid() {
        with_tree(
            "<p id=a>x</p>",
            "p { width: 10px; color: red } #a { width: red; color: 10px }",
            |t| {
                let a = by_id(t, "a").unwrap();
                assert_eq!(a.width, Length::Px(10.0));
                assert_eq!(a.color, red());
            },
        );
    }
}
