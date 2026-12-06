//! CSS data types: what the CSS parser makes.
//!
//! ```text
//! nav a, h1.title { color: #333; margin: 0 8px !important }
//! └──── selectors ┘ └────────── declarations ─────────────┘
//! └─────────────────────────── rule ──────────────────────┘
//! ```
//!
//! A stylesheet is a list of rules. A rule has a list of selectors and a list of declarations.
//! A selector tells which elements the rule applies to. A declaration sets one property.
//!
//! Selectors. A selector is a pattern that an element matches or does not match. This toy knows type
//! selectors (`p`), the universal selector (`*`), id selectors (`#main`), class selectors (`.intro`), and
//! two combinators: descendant (`nav a`) and child (`nav > a`).
//!
//! Specificity. When two rules set the same property on one element, the more specific selector wins.
//! Specificity is a triple (a, b, c): ids, classes, and tags.
//!
//! Values. Each declaration value is a list of typed `Value` items: keywords, lengths, percentages,
//! numbers, colors, strings, and other text.
//!
//! Colors. A `Color` has four 8-bit channels: red, green, blue, and alpha.
//!
//! The data model has no link to the DOM. The style stage (`style/`) matches selectors to elements and
//! turns values into computed values. A real browser stores much more: at-rules, media queries,
//! the source position of each rule, and an index of rules by id, class, and tag for fast matching.

use std::fmt;

/// A parsed stylesheet: the rules in source order.
///
/// The order matters. When two declarations have the same importance and specificity, the later one wins.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stylesheet {
    /// The style rules in source order. At-rules and rules that are not valid are not in the list.
    pub rules: Vec<Rule>,
}

/// One style rule: `selectors { declarations }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// The rule applies to an element that matches one or more of these selectors.
    pub selectors: Vec<Selector>,
    /// The declarations in the block, in source order.
    pub declarations: Vec<Declaration>,
}

/// A complex selector, for example `nav > ul a.active`.
///
/// It is a list of compound selectors with a combinator between each pair:
/// `compounds = [nav, ul, a.active]`, `combinators = [Child, Descendant]`.
///
/// The last compound (`a.active`) is the "subject": the element that the rule styles. The other
/// compounds are conditions on its ancestors.
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    /// The compound selectors from left to right.
    pub compounds: Vec<Compound>,
    /// Always one item fewer than `compounds`.
    ///
    /// `combinators[i]` is between `compounds[i]` and `compounds[i + 1]`.
    pub combinators: Vec<Combinator>,
}

/// How two compound selectors relate.
///
/// CSS also has the `+` (next sibling) and `~` (later sibling) combinators. This toy does not support them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Combinator {
    /// `a b`: b is inside a, at any depth.
    Descendant,
    /// `a > b`: b is a direct child of a.
    Child,
}

/// Conditions on one element, for example `p.intro.big#first`.
/// An element matches if it meets all conditions.
///
/// A compound with no conditions (`*`) matches all elements.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compound {
    /// The tag name. `None` for `*` or for no tag (`.intro`).
    pub tag: Option<String>,
    /// The id from `#name`, with its case kept. If a compound has two ids, the parser keeps the last.
    pub id: Option<String>,
    /// The class names from `.name`, with their case kept. The element must have all of them.
    pub classes: Vec<String>,
}

/// Selector specificity: (ids, classes, tags).
///
/// When two rules set the same property on one element, the rule with the
/// higher specificity wins. Rust compares tuples item by item, so one id
/// is stronger than any number of classes.
///
/// The CSS specification calls the three items a, b, and c. For example, `nav ul a.active` is
/// (0, 1, 3) and `#main` is (1, 0, 0). `*` and the combinators add nothing.
pub type Specificity = (usize, usize, usize);

impl Selector {
    /// Returns the specificity of this selector: the sum over all its compounds.
    pub fn specificity(&self) -> Specificity {
        // Each compound adds 1 to `a` for an id, 1 to `b` for each class, and 1 to `c` for a tag.
        self.compounds.iter().fold((0, 0, 0), |(a, b, c), part| {
            (
                a + usize::from(part.id.is_some()),
                b + part.classes.len(),
                c + usize::from(part.tag.is_some()),
            )
        })
    }
}

/// One declaration: a property name and its value, for example `margin: 0 8px`.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// Property name in lowercase, for example "margin".
    pub name: String,
    /// One property can have more than one value, for example `margin: 0 8px`.
    pub values: Vec<Value>,
    /// The declaration ends with `!important`.
    ///
    /// An important declaration wins over all normal declarations, whatever their specificity.
    pub important: bool,
}

/// One part of a declaration value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// An identifier, in lowercase. For example `block`, `bold`, `auto`.
    Keyword(String),
    /// A number with a length unit, for example `12px` or `1.5em`.
    Length(f32, Unit),
    /// A number with `%`, for example `50%`. The value 50% is stored as 50.0, not 0.5.
    Percentage(f32),
    /// A number with no unit, for example the `1.5` in `line-height: 1.5`.
    Number(f32),
    /// A color from a name, a hex code, or `rgb()`.
    Color(Color),
    /// A quoted string, without the quotes.
    Str(String),
    /// A value that we do not parse, for example `url(a.png)`, `calc(1px + 2em)`, or `,`.
    Other(String),
}

/// A length unit.
///
/// Absolute units (`px`, `pt`) have a fixed size. Relative units (`em`, `rem`) depend on a font size, so
/// the style stage converts them to pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    /// A CSS pixel: 1/96 of an inch. On a high-density screen, one CSS pixel covers more than one device pixel.
    Px,
    /// A multiple of the font size of the element. For `font-size` itself, the font size of the parent.
    Em,
    /// A multiple of the font size of the root element (`<html>`).
    Rem,
    /// A point: 1/72 of an inch, so 1pt is 4/3 px.
    Pt,
}

/// A color with red, green, blue, and alpha (opacity) channels. Alpha 255 is opaque.
///
/// Each channel is 0 to 255. Alpha 0 is fully transparent. Values between 0 and 255 let the color
/// below show through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    /// The red channel.
    pub r: u8,
    /// The green channel.
    pub g: u8,
    /// The blue channel.
    pub b: u8,
    /// The alpha channel: 0 is transparent, 255 is opaque.
    pub a: u8,
}

impl Color {
    /// Opaque black. The initial value of the `color` property.
    pub const BLACK: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    /// Opaque white. The default page background.
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    /// A color that does not show. The initial value of `background-color`.
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
}

// Display: print the stylesheet as CSS text again. `--dump-css` uses this.

/// Prints each rule, one after the other.
impl fmt::Display for Stylesheet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for rule in &self.rules {
            write!(f, "{rule}")?;
        }
        Ok(())
    }
}

/// Prints one selector on each line with its specificity in a comment, then one declaration on each line.
impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A comma follows each selector except the last. The last selector opens the block.
        for (i, selector) in self.selectors.iter().enumerate() {
            let sep = if i + 1 < self.selectors.len() {
                ","
            } else {
                " {"
            };
            let (a, b, c) = selector.specificity();
            writeln!(f, "{selector}{sep}  /* specificity ({a},{b},{c}) */")?;
        }
        for d in &self.declarations {
            write!(f, "  {}:", d.name)?;
            for v in &d.values {
                write!(f, " {v}")?;
            }
            let important = if d.important { " !important" } else { "" };
            writeln!(f, "{important};")?;
        }
        // `}}` in a format string prints one `}`.
        writeln!(f, "}}")
    }
}

/// Prints the selector in CSS syntax, for example `nav > ul a.active`.
impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, compound) in self.compounds.iter().enumerate() {
            // Print the combinator between this compound and the one before it.
            if i > 0 {
                match self.combinators[i - 1] {
                    Combinator::Descendant => write!(f, " ")?,
                    Combinator::Child => write!(f, " > ")?,
                }
            }
            write!(f, "{compound}")?;
        }
        Ok(())
    }
}

/// Prints the compound in CSS syntax: tag, then id, then classes. An empty compound prints `*`.
impl fmt::Display for Compound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.tag {
            Some(tag) => write!(f, "{tag}")?,
            None if self.id.is_none() && self.classes.is_empty() => write!(f, "*")?,
            None => {}
        }
        if let Some(id) = &self.id {
            write!(f, "#{id}")?;
        }
        for class in &self.classes {
            write!(f, ".{class}")?;
        }
        Ok(())
    }
}

/// Prints the value in CSS syntax. A string gets double quotes again.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Keyword(k) => write!(f, "{k}"),
            Value::Length(n, unit) => {
                let unit = match unit {
                    Unit::Px => "px",
                    Unit::Em => "em",
                    Unit::Rem => "rem",
                    Unit::Pt => "pt",
                };
                write!(f, "{n}{unit}")
            }
            Value::Percentage(n) => write!(f, "{n}%"),
            Value::Number(n) => write!(f, "{n}"),
            Value::Color(c) => write!(f, "{c}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Other(s) => write!(f, "{s}"),
        }
    }
}

/// Prints the color in the modern `rgb()` syntax, for example `rgb(255 0 0)` or `rgb(0 0 0 / 0.50)`.
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            write!(f, "rgb({} {} {})", self.r, self.g, self.b)
        } else {
            // CSS writes alpha as 0 to 1, so divide the 0-255 channel by 255.
            let alpha = f32::from(self.a) / 255.0;
            write!(f, "rgb({} {} {} / {alpha:.2})", self.r, self.g, self.b)
        }
    }
}
