//! Style: give each DOM node its computed style.
//!
//! ```text
//! DOM tree + stylesheets  --style-->  style tree (each node + its ComputedStyle)
//! ```
//!
//! The DOM tells what the page contains. The stylesheets tell how each part looks. The style
//! stage joins the two: for each DOM node, it finds the value of each CSS property. Layout and
//! paint then read only the style tree. They do not read CSS rules.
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
//! stylesheet, `ua.css`. The author (the page) has `<style>` elements, linked stylesheets, and
//! `style` attributes. The author origin wins, so a page can change every browser default.
//!
//! "Specificity" measures how exact a selector is. It is three numbers: the count of ids, the
//! count of classes, and the count of tags. `p.intro` is (0,1,1) and `#main` is (1,0,0).
//! The numbers compare from left to right, so one id wins over any count of classes.
//!
//! The `hidden` attribute. An element with `hidden` gets `display: none` at the user-agent
//! origin, so a page rule can show the element again.
//!
//! Presentational hints are the old HTML attributes that set style, for example
//! `<td bgcolor=red>`. We turn them into CSS declarations with the lowest author priority.
//!
//! Elements with `display: none` are not in the style tree. They take no space and show nothing.
//!
//! A real browser does the same steps, but it shares computed styles between elements and
//! styles again only the elements that a change affects. It also supports more origins (user
//! stylesheets, animations), cascade layers, and custom properties (`--x`). This toy styles
//! the full page one time, when it loads.

mod computed;
mod media;
mod selector;

use std::rc::Rc;
use std::sync::LazyLock;

use crate::css::{self, Declaration, Selector, Specificity, Stylesheet, Value};
use crate::html::{Element, Node, NodeKind, collapse_whitespace};
use crate::images::Image;
pub use computed::{ComputedStyle, Display, Length, TextAlign};
use computed::{SIDES, Specified, compute, expand};
pub use media::media_matches;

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
/// The style tree owns its data: `node` is a copy of the DOM node without its children.
/// Then a loaded page can keep its style tree without a borrow of the DOM.
pub struct StyledNode {
    /// The DOM node (element, text, or document), without its children.
    pub node: Node,
    /// The computed value of each supported property.
    pub style: ComputedStyle,
    /// The styled children. A child with `display: none` or a comment is not here.
    pub children: Vec<StyledNode>,
    /// The `href` of the nearest `<a>` element that contains this node (or is this node).
    /// A click on the text of this node follows the link.
    pub link: Option<String>,
    /// For an `<img>` element: the decoded image. The page fills it in after it loads the images.
    pub image: Option<Rc<Image>>,
}

/// Makes the style tree for `document`. `sheets` lists each stylesheet with its origin.
///
/// The order of `sheets` is the source order: for equal specificity, a later stylesheet wins.
pub fn style_tree(document: &Node, sheets: &[(Origin, &Stylesheet)]) -> StyledNode {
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
        .filter_map(|child| build(child, &root_style, None, &mut ancestors, sheets))
        .collect();
    StyledNode {
        node: shallow_copy(document),
        style: root_style,
        children,
        link: None,
        image: None,
    }
}

/// Copies a node without its children.
fn shallow_copy(node: &Node) -> Node {
    Node {
        kind: node.kind.clone(),
        children: Vec::new(),
    }
}

/// Styles `node` and its subtree. Returns `None` if the node is not shown.
///
/// `parent` is the computed style of the parent, for inheritance. `parent_link` is the
/// `href` of the nearest enclosing `<a>`. `ancestors` lists the ancestor elements; the
/// function pushes `node` before it styles the children, and pops it after.
fn build<'a>(
    node: &'a Node,
    parent: &ComputedStyle,
    parent_link: Option<&str>,
    ancestors: &mut Vec<&'a Element>,
    sheets: &[(Origin, &Stylesheet)],
) -> Option<StyledNode> {
    let element = match &node.kind {
        // Text has no style of its own. It inherits from its parent element.
        NodeKind::Text(_) => {
            return Some(StyledNode {
                node: shallow_copy(node),
                style: ComputedStyle::inherit(parent),
                children: Vec::new(),
                link: parent_link.map(str::to_string),
                image: None,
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

    // An `<a href>` starts a new link. Other elements keep the link of their parent.
    let link = match element.attr("href") {
        Some(href) if element.tag == "a" => Some(href),
        _ => parent_link,
    };

    // The element is an ancestor of its children while we style them.
    ancestors.push(element);
    let children = node
        .children
        .iter()
        .filter_map(|child| build(child, &style, link, ancestors, sheets))
        .collect();
    ancestors.pop();

    Some(StyledNode {
        node: shallow_copy(node),
        style,
        children,
        link: link.map(str::to_string),
        image: None,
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
    let hints = presentational_hints(element, ancestors);
    let mut matched: Vec<(CascadeKey, &Declaration)> = Vec::new();

    if element.attr("hidden").is_some() {
        // Specificity (0,1,0): an attribute selector counts like a class.
        matched.push(((false, Origin::UserAgent, (0, 1, 0), 0, 0, 0), &HIDDEN));
    }

    // Presentational hints act like author rules with specificity 0 that come before all
    // author stylesheets. So they use stylesheet index 0, and the stylesheets start at 1.
    for (i, decl) in hints.iter().enumerate() {
        matched.push(((false, Origin::Author, (0, 0, 0), 0, 0, i), decl));
    }

    for (sheet_index, (origin, sheet)) in (1..).zip(sheets) {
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

/// Returns the presentational hints of `element`: the HTML attributes that set style.
///
/// Before CSS, HTML had attributes for style: `<td bgcolor="#f60" width="50%" align="center">`.
/// Browsers still support them, and many old pages (for example Hacker News) use them. We turn
/// them into CSS text and parse it with the CSS parser.
///
/// `ancestors` gives the enclosing `<table>`, because table attributes such as `cellpadding`
/// style the cells.
fn presentational_hints(element: &Element, ancestors: &[&Element]) -> Vec<Declaration> {
    let tag = element.tag.as_str();
    // An attribute with only spaces counts as missing.
    let attr = |name: &str| element.attr(name).map(str::trim).filter(|v| !v.is_empty());
    // The nearest enclosing table. A cell can be inside a nested table.
    let table = ancestors.iter().rev().find(|e| e.tag == "table");
    let mut css = String::new();

    // `bgcolor` works on any element that has it: `<body>`, `<table>`, `<tr>`, `<td>`.
    if let Some(color) = attr("bgcolor") {
        css += &format!("background-color: {};", legacy_color(color));
    }
    // `width` and `height` apply only to the elements that HTML lists for them.
    if matches!(tag, "table" | "td" | "th" | "img" | "hr" | "col" | "iframe")
        && let Some(width) = attr("width").and_then(html_length)
    {
        css += &format!("width: {width};");
    }
    if matches!(tag, "table" | "td" | "th" | "tr" | "img" | "iframe")
        && let Some(height) = attr("height").and_then(html_length)
    {
        css += &format!("height: {height};");
    }
    // `align="center"` on a table centers the table box. On other elements it aligns the text.
    if let Some(align) = attr("align").map(str::to_ascii_lowercase) {
        if tag == "table" && align == "center" {
            css += "margin-left: auto; margin-right: auto;";
        } else if matches!(
            tag,
            "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "tr" | "caption"
        ) {
            css += &format!("text-align: {align};");
        }
    }
    // `<font color>` and `<body text>` set the text color.
    if tag == "font"
        && let Some(color) = attr("color")
    {
        css += &format!("color: {};", legacy_color(color));
    }
    if tag == "body"
        && let Some(color) = attr("text")
    {
        css += &format!("color: {};", legacy_color(color));
    }
    // `<table border=N>` draws an outer border N pixels wide.
    if tag == "table"
        && let Some(border) = table_border(element)
        && border > 0
    {
        css += &format!("border: {border}px solid gray;");
    }
    // Two table attributes style the cells, not the table: `cellpadding` gives each cell its
    // padding, and a table border gives each cell a 1px border.
    if matches!(tag, "td" | "th")
        && let Some(table) = table
    {
        if let Some(padding) = table.attr("cellpadding").and_then(html_length) {
            css += &format!("padding: {padding};");
        }
        if table_border(table).is_some_and(|b| b > 0) {
            css += "border: 1px solid gray;";
        }
    }
    css::parse_declarations(&css)
}

/// The width of the `border` attribute of a table, in pixels. HTML uses 1 when the value is
/// empty or is not a number, so `<table border>` has borders.
///
/// Returns `None` if the table has no `border` attribute. Only the leading digits count:
/// `border="2px"` gives 2.
fn table_border(table: &Element) -> Option<u32> {
    let value = table.attr("border")?.trim();
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    Some(digits.parse().unwrap_or(1))
}

/// Turns an HTML length attribute into CSS: "50" gives "50px", "50%" stays "50%".
/// The cascade drops a negative length, as for CSS.
///
/// Returns `None` if the value is not a number, for example "auto".
fn html_length(value: &str) -> Option<String> {
    let value = value.trim();
    // HTML lengths have no unit (pixels) or a `%`. Some pages write "50px", so accept it too.
    let (number, unit) = match value.strip_suffix('%') {
        Some(percent) => (percent.trim(), "%"),
        None => (value.trim_end_matches("px"), "px"),
    };
    number.parse::<f32>().ok().map(|n| format!("{n}{unit}"))
}

/// Turns an HTML color attribute (`bgcolor`, `color`, `text`) into a CSS color.
///
/// A name, for example `red`, stays the same. For all other values HTML uses the legacy
/// color rules: `ff6600` and `#f60` work, and also values that are not CSS colors.
/// For example `f60` gives `#0f0600`, because each of the three parts is one digit.
///
/// The HTML specification defines these rules ("rules for parsing a legacy color value"), so
/// that all browsers show old pages with the same colors.
///
/// ```text
/// "ff6600"  -> "#ff6600"   (no '#' is necessary)
/// "#12345"  -> "#123450"   (pad to 6 digits: "12", "34", "50")
/// "f60"     -> "#0f0600"   (three parts of one digit: "f", "6", "0")
/// ```
fn legacy_color(value: &str) -> String {
    let value = value.trim();
    // Keep a 3-digit CSS hex color and a color name. The CSS parser reads them.
    let short_hex = value.len() == 4
        && value.starts_with('#')
        && value[1..].chars().all(|c| c.is_ascii_hexdigit());
    if short_hex || value.chars().all(|c| c.is_ascii_alphabetic()) {
        return value.to_string();
    }
    // A character that is not a hex digit counts as '0'. Add zeros to make three equal parts.
    // The specification uses at most 128 characters. An empty value becomes "000".
    let mut digits: Vec<char> = value
        .strip_prefix('#')
        .unwrap_or(value)
        .chars()
        .take(128)
        .map(|c| if c.is_ascii_hexdigit() { c } else { '0' })
        .collect();
    digits.resize(digits.len().max(1).next_multiple_of(3), '0');
    // The parts are red, green, and blue. Keep the last 8 digits of each part. Then remove the
    // leading zeros that all parts have, but keep 2 digits. Then keep the first 2 digits.
    let parts: Vec<&[char]> = digits
        .chunks(digits.len() / 3)
        .map(|p| &p[p.len().saturating_sub(8)..])
        .collect();
    // `skip` counts the leading positions where all three parts have '0'.
    let skip = (0..parts[0].len().saturating_sub(2))
        .take_while(|&i| parts.iter().all(|p| p[i] == '0'))
        .count();
    // A part with one digit gets a leading '0': "f" becomes "0f".
    let hex: String = parts
        .iter()
        .map(|p| format!("{:0>2}", p[skip..].iter().take(2).collect::<String>()))
        .collect();
    format!("#{}", hex.to_ascii_lowercase())
}

impl StyledNode {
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
        Display::Table => "table",
        Display::TableRow => "table-row",
        Display::TableCell => "table-cell",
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

    // Table and cell attributes become styles, and an author rule wins over them.
    #[test]
    fn presentational_hints() {
        with_tree(
            "<table cellpadding=5 border=1><tr><td id=a bgcolor=ff0000 align=center width=40>x</td>\
             <td id=b bgcolor=red>y</td></tr></table>",
            "#b { background-color: blue }",
            |t| {
                let a = by_id(t, "a").unwrap();
                assert_eq!(a.background_color, red()); // "ff0000" without '#' works.
                assert_eq!(a.width, Length::Px(40.0));
                assert_eq!(a.padding[0], Length::Px(5.0)); // From the table's cellpadding.
                assert_eq!(a.border_width[0], 1.0); // A table with border=1 gives cells a border.
                assert_eq!(a.text_align, computed::TextAlign::Center);
                // An author rule wins over a presentational hint.
                let b = by_id(t, "b").unwrap();
                assert_eq!(b.background_color.b, 255);
            },
        );
    }

    // `<table border>` without a value has a 1px border, and `border=0` has none.
    #[test]
    fn table_border_without_a_value_is_one() {
        with_tree(
            "<table id=t border><tr><td id=c>x</td></tr></table>",
            "",
            |t| {
                assert_eq!(by_id(t, "t").unwrap().border_width[0], 1.0);
                assert_eq!(by_id(t, "c").unwrap().border_width[0], 1.0);
            },
        );
        with_tree(
            "<table id=t border=0><tr><td id=c>x</td></tr></table>",
            "",
            |t| {
                assert_eq!(by_id(t, "c").unwrap().border_width[0], 0.0);
            },
        );
    }

    // The legacy color rules give the same colors as other browsers for old pages.
    #[test]
    fn legacy_colors() {
        assert_eq!(legacy_color("red"), "red");
        assert_eq!(legacy_color("#f60"), "#f60");
        assert_eq!(legacy_color("ff6600"), "#ff6600");
        assert_eq!(legacy_color("#FF6600"), "#ff6600");
        assert_eq!(legacy_color("f60"), "#0f0600");
        assert_eq!(legacy_color("#12345"), "#123450");
    }

    // A negative size is dropped, in CSS and in HTML attributes, so the earlier value stays.
    #[test]
    fn negative_sizes_are_not_valid() {
        with_tree(
            "<div id=a style='width:-50px; padding-right:-4px; border: -2px solid'>x</div>\
             <hr id=b width=-40>",
            "div { width: 10px; padding: 1px; border: 1px solid }",
            |t| {
                let a = by_id(t, "a").unwrap();
                assert_eq!(a.width, Length::Px(10.0));
                assert_eq!(a.padding[1], Length::Px(1.0));
                assert_eq!(a.border_width[0], 1.0);
                assert_eq!(by_id(t, "b").unwrap().width, Length::Auto);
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
                    css::Color::TRANSPARENT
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
