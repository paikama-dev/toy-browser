//! Computed values: the final value of each property for one element.
//!
//! ```text
//! specified values + parent ComputedStyle  --compute-->  ComputedStyle
//! { "font-size": [2em], ... }   font_size 16px             font_size 32px, ...
//! ```
//!
//! The cascade gives "specified values": the CSS values that won, for example
//! `font-size: 2em` or `margin-top: 0.67em`. Computing turns them into values
//! that layout can use directly: `2em` becomes `32px` when the parent font size is 16px.
//!
//! Some properties are inherited: if no rule sets them, the element uses the
//! value of its parent. `color` and `font-size` are inherited, so the text in a
//! `<p>` gets the color of the `<body>`. `margin` and `background-color` are not
//! inherited: a child does not get the margin of its parent.
//!
//! The CSS specification marks each property as inherited or not. The rule of thumb: text
//! properties (color, font, alignment) inherit, because a page sets them one time on `<body>`.
//! Box properties (margin, border, width, background) do not inherit, because a box inside a
//! box with a border does not usually want its own border.
//!
//! A shorthand property sets several longhand properties in one declaration. For example
//! `margin: 0 8px` sets `margin-top`, `margin-right`, `margin-bottom`, and `margin-left`.
//! We expand each shorthand into its longhands before the cascade picks the winners.
//!
//! A declaration that is not valid is dropped, as if it was not in the stylesheet. CSS
//! specifies this so that old browsers can skip new syntax and use an earlier declaration.
//!
//! Units: `px` is a CSS pixel. `em` is the font size of the element. `rem` is the font size
//! of the root element. `pt` is a print point (1/72 inch). `%` depends on the property: for
//! `font-size` it is a part of the parent font size, and for widths it waits for layout.
//!
//! A real browser computes several hundred properties. It shares one computed style between
//! elements with the same style, to save memory. We support the subset of properties that our
//! layout and paint use.

use std::collections::HashMap;

use crate::css::{Color, Declaration, Unit, Value};

/// How an element takes part in layout.
///
/// The `display` property sets it. The HTML tag does not: the user-agent stylesheet gives
/// `<div>` the value `block`, and the page can change that.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Display {
    /// Starts on a new line and uses the full width: `<div>`, `<p>`, `<h1>`.
    Block,
    /// Flows in a line with text: `<span>`, `<a>`, `<b>`.
    Inline,
    /// Not shown, and takes no space: `<head>`, `<script>`.
    None,
    /// A table: rows of cells, in columns (`<table>`).
    Table,
    /// A row of a table (`<tr>`).
    TableRow,
    /// A cell of a table row (`<td>`, `<th>`).
    TableCell,
}

/// A length that layout must finish. A percentage depends on the width of the
/// containing block, and only layout knows that width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// Layout chooses the value. For `width`, a block uses the full width of its container.
    Auto,
    /// An absolute length in CSS pixels. `em`, `rem`, and `pt` are already converted.
    Px(f32),
    /// A percentage, for example `50.0` for `50%`, of the width of the containing block.
    Percent(f32),
}

/// The horizontal position of the lines of text in a block (`text-align`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextAlign {
    /// Lines start at the left edge.
    Left,
    /// Lines are in the middle, with equal space on the two sides.
    Center,
    /// Lines end at the right edge.
    Right,
}

/// Indexes into the `[_; 4]` arrays, in CSS order.
///
/// CSS always lists sides in clockwise order from the top: top, right, bottom, left.
pub const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// The computed value of each supported property, for one element or text node.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    // Inherited properties.
    /// The text color (`color`). Also the default border color (`currentcolor`).
    pub color: Color,
    /// In pixels.
    pub font_size: f32,
    /// `font-weight` is `bold`, `bolder`, or 600 and more.
    pub bold: bool,
    /// `font-style` is `italic` or `oblique`.
    pub italic: bool,
    /// The alignment of the lines of text in a block (`text-align`).
    pub text_align: TextAlign,
    /// `white-space: pre`: keep spaces and line breaks.
    pub pre: bool,
    /// `text-decoration: underline`. CSS does not inherit it, but it draws the
    /// line under all text in the element, so the effect is the same.
    pub underline: bool,

    // Properties that are not inherited.
    /// How the element takes part in layout.
    pub display: Display,
    /// The color behind the content and padding. `TRANSPARENT` shows the parent behind it.
    pub background_color: Color,
    /// The space outside the border, for each side in `SIDES` order.
    pub margin: [Length; 4],
    /// The space between the border and the content, for each side in `SIDES` order.
    pub padding: [Length; 4],
    /// In pixels. Zero if the border style is `none`.
    pub border_width: [f32; 4],
    /// The border color of each side.
    pub border_color: [Color; 4],
    /// The width of the content box. `Auto` lets layout choose.
    pub width: Length,
    /// The height of the content box. `Auto` makes it as tall as its content.
    pub height: Length,
    /// `Auto` means `none`: no maximum.
    pub max_width: Length,
}

/// The font size of the root element. `rem` units use it.
///
/// 16px is the default font size of all major browsers.
const ROOT_FONT_SIZE: f32 = 16.0;

impl Default for ComputedStyle {
    /// The initial value of each property, from the CSS specifications.
    ///
    /// A property gets its initial value when it is not inherited and no rule sets it.
    fn default() -> Self {
        ComputedStyle {
            color: Color::BLACK,
            font_size: ROOT_FONT_SIZE,
            bold: false,
            italic: false,
            text_align: TextAlign::Left,
            pre: false,
            underline: false,
            // The initial value of `display` is `inline`. The user-agent stylesheet makes
            // `<div>`, `<p>`, and the other block elements `block`.
            display: Display::Inline,
            background_color: Color::TRANSPARENT,
            margin: [Length::Px(0.0); 4],
            padding: [Length::Px(0.0); 4],
            border_width: [0.0; 4],
            border_color: [Color::BLACK; 4],
            width: Length::Auto,
            height: Length::Auto,
            max_width: Length::Auto,
        }
    }
}

impl ComputedStyle {
    /// The start style of a child: inherited properties come from `parent`,
    /// and the other properties have their initial values.
    ///
    /// A text node uses this style as its full style, because text has no rules of its own.
    pub fn inherit(parent: &ComputedStyle) -> ComputedStyle {
        ComputedStyle {
            color: parent.color,
            font_size: parent.font_size,
            bold: parent.bold,
            italic: parent.italic,
            text_align: parent.text_align,
            pre: parent.pre,
            underline: parent.underline,
            ..ComputedStyle::default()
        }
    }
}

/// Specified values after the cascade: longhand property name to its values.
///
/// Example: `{"margin-top": [Length(1.0, Em)], "color": [Color(red)]}`.
pub type Specified = HashMap<String, Vec<Value>>;

/// Splits a shorthand declaration into longhand declarations.
///
/// `margin: 1px 2px` gives `margin-top: 1px`, `margin-right: 2px`, `margin-bottom: 1px`,
/// `margin-left: 2px`. A longhand declaration gives itself.
///
/// A declaration that is not valid gives nothing, so an earlier valid declaration for the
/// property still applies: `width: -50px` or `width: red` after `width: 10px` gives 10px.
/// If one longhand of a shorthand is not valid, the full shorthand is not valid.
pub fn expand(decl: &Declaration) -> Vec<(String, Vec<Value>)> {
    let longhands = expand_unchecked(decl);
    // Check after the expansion: then one check per longhand covers all shorthands.
    if longhands
        .iter()
        .all(|(name, values)| is_valid(name, values))
    {
        longhands
    } else {
        Vec::new()
    }
}

/// Returns false if a longhand declaration has a value that `compute` cannot use.
/// We check the properties with length and color values. For the other properties,
/// `compute` ignores a value that it does not know.
///
/// The check must happen before the cascade. If a value that is not valid won the cascade,
/// it would hide an earlier valid value for the same property.
fn is_valid(name: &str, values: &[Value]) -> bool {
    let [value] = values else {
        return true; // `compute` uses only properties with one value.
    };
    // The CSS-wide keywords are valid for every property.
    if let Value::Keyword(k) = value
        && matches!(k.as_str(), "inherit" | "initial" | "unset")
    {
        return true;
    }
    // Sizes, padding, and border widths cannot be negative. Margins can.
    let non_negative = |l: Option<Length>| match l {
        Some(Length::Px(v) | Length::Percent(v)) => v >= 0.0,
        Some(Length::Auto) => true,
        None => false,
    };
    let is_color = matches!(value, Value::Color(_))
        || matches!(value, Value::Keyword(k) if k == "currentcolor");
    // Group the side longhands by their property: "padding-left" checks as "padding".
    // The `16.0` font size has no effect on the result: only the sign and the type count.
    match split_side(name).map_or(name, |(prop, _)| prop) {
        "width" | "height" | "max-width" | "padding" => non_negative(length(value, 16.0)),
        "margin" => length(value, 16.0).is_some(),
        "border-width" => border_width_px(value, 16.0).is_some_and(|w| w >= 0.0),
        "color" | "background-color" | "border-color" => is_color,
        "font-size" => font_size(values, 16.0).is_some_and(|px| px >= 0.0),
        _ => true,
    }
}

/// Splits a shorthand declaration into longhands, without a validity check. `expand` calls it.
///
/// A property that is not a shorthand gives itself unchanged.
fn expand_unchecked(decl: &Declaration) -> Vec<(String, Vec<Value>)> {
    let name = decl.name.as_str();
    let values = &decl.values;
    match name {
        // `margin: 1px 2px` gives `margin-top`, `margin-right`, ... in `SIDES` order.
        "margin" | "padding" => sides(values)
            .into_iter()
            .zip(SIDES)
            .map(|(v, side)| (format!("{name}-{side}"), vec![v]))
            .collect(),
        // `border-width: 1px 2px` gives `border-top-width`, `border-right-width`, ...
        "border-width" | "border-style" | "border-color" => {
            let part = &name["border-".len()..];
            sides(values)
                .into_iter()
                .zip(SIDES)
                .map(|(v, side)| (format!("border-{side}-{part}"), vec![v]))
                .collect()
        }
        // `border: 1px solid red` sets the width, style, and color of all four sides.
        "border" => SIDES
            .iter()
            .flat_map(|side| expand_border(side, values))
            .collect(),
        // `border-left: none` sets the width, style, and color of one side.
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            expand_border(&name["border-".len()..], values)
        }
        // A shorthand sets all its longhands. A longhand that it does not give gets its
        // initial value, so `background: none` makes the color transparent.
        "background" => {
            let color = values
                .iter()
                .find(|v| matches!(v, Value::Color(_)))
                .cloned()
                .unwrap_or(Value::Color(Color::TRANSPARENT));
            vec![("background-color".to_string(), vec![color])]
        }
        "font" => expand_font(values),
        // `text-decoration-line` is the newer longhand. We store its value in the property
        // that `compute` reads.
        "text-decoration-line" => vec![("text-decoration".to_string(), values.clone())],
        _ => vec![(name.to_string(), values.clone())],
    }
}

/// The 1 to 4 values of `margin`, `padding`, and similar properties:
/// 1 value: all sides. 2: top/bottom, left/right. 3: top, left/right, bottom. 4: top, right, bottom, left.
///
/// Returns 4 values in `SIDES` order. Returns no values if there are 0 or more than 4.
fn sides(values: &[Value]) -> Vec<Value> {
    let v = values;
    match v.len() {
        1 => vec![v[0].clone(), v[0].clone(), v[0].clone(), v[0].clone()],
        // A missing side copies the opposite side: bottom copies top, left copies right.
        2 => vec![v[0].clone(), v[1].clone(), v[0].clone(), v[1].clone()],
        3 => vec![v[0].clone(), v[1].clone(), v[2].clone(), v[1].clone()],
        4 => v.to_vec(),
        _ => Vec::new(), // Not valid: ignore the declaration.
    }
}

/// The keywords of `border-style`. `expand_border` uses them to find the style part.
const BORDER_STYLES: &[&str] = &[
    "none", "hidden", "solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset",
];

/// `border-top: 1px solid red`. The parts can be in any order, and each part is optional.
///
/// `side` is "top", "right", "bottom", or "left". Returns the three longhands of that side.
fn expand_border(side: &str, values: &[Value]) -> Vec<(String, Vec<Value>)> {
    // Parts that are not given get their initial values.
    let mut width = Value::Keyword("medium".into());
    let mut style = Value::Keyword("none".into());
    let mut color = Value::Keyword("currentcolor".into());
    // Each part has a different type, so the type tells which part a value is.
    // A value that is not a style or a color must be the width.
    for v in values {
        match v {
            Value::Keyword(k) if BORDER_STYLES.contains(&k.as_str()) => style = v.clone(),
            Value::Color(_) => color = v.clone(),
            _ => width = v.clone(),
        }
    }
    vec![
        (format!("border-{side}-width"), vec![width]),
        (format!("border-{side}-style"), vec![style]),
        (format!("border-{side}-color"), vec![color]),
    ]
}

/// `font: italic bold 16px/1.5 Arial, sans-serif`. We use the style, weight, and size.
/// The family and line height are ignored.
///
/// Returns `font-style` and `font-weight` (with `normal` when not given), and `font-size`
/// when a size is given.
fn expand_font(values: &[Value]) -> Vec<(String, Vec<Value>)> {
    let mut style = Value::Keyword("normal".into());
    let mut weight = Value::Keyword("normal".into());
    let mut size = None;
    // The style and weight come before the size. The first length, percentage, or size
    // keyword is the size. The values after it are the line height and the family.
    for v in values {
        match v {
            Value::Keyword(k) if k == "italic" || k == "oblique" => style = v.clone(),
            Value::Keyword(k) if k == "bold" || k == "bolder" || k == "lighter" => {
                weight = v.clone()
            }
            // A number before the size is a numeric weight, for example `700`.
            Value::Number(_) if size.is_none() => weight = v.clone(),
            Value::Length(..) | Value::Percentage(_) if size.is_none() => size = Some(v.clone()),
            Value::Keyword(k) if size.is_none() && font_size_keyword(k, 16.0).is_some() => {
                size = Some(v.clone())
            }
            _ => {}
        }
    }
    let mut out = vec![
        ("font-style".to_string(), vec![style]),
        ("font-weight".to_string(), vec![weight]),
    ];
    if let Some(size) = size {
        out.push(("font-size".to_string(), vec![size]));
    }
    out
}

/// Turns specified values into computed values. `parent` is the computed style of the parent element.
///
/// The CSS-wide keywords `inherit`, `initial`, and `unset` make us skip the
/// declaration. Then an inherited property keeps the value of the parent, and
/// another property keeps its initial value. That is the result of `unset`,
/// and in most real cases it is also the result of `inherit` and `initial`.
pub fn compute(specified: &Specified, parent: &ComputedStyle) -> ComputedStyle {
    // Start from inheritance: inherited properties have the parent values, and the others
    // have their initial values. Each specified value then replaces one property.
    let mut style = ComputedStyle::inherit(parent);

    // Font size first: `em` values in the other properties use it.
    // The font size itself uses the parent font size for `em` and `%`.
    if let Some(px) = specified
        .get("font-size")
        .and_then(|v| font_size(v, parent.font_size))
    {
        style.font_size = px;
    }
    let em = style.font_size;

    // The three border longhands of a side depend on each other. So collect them here, and
    // combine them after the loop.
    let mut border_style = [false; 4]; // true if a visible style (not none or hidden) is set.
    let mut border_width = [3.0; 4]; // The initial width is `medium`: 3px.
    let mut border_color: [Option<Color>; 4] = [None; 4];

    for (name, values) in specified {
        let [value] = values.as_slice() else {
            continue; // All the longhand properties that we support have one value.
        };
        if let Value::Keyword(k) = value
            && matches!(k.as_str(), "inherit" | "initial" | "unset")
        {
            continue;
        }

        match name.as_str() {
            "display" => {
                if let Value::Keyword(k) = value {
                    // Map each `display` keyword to the nearest layout that we support.
                    // Flex and grid containers lay out as blocks, and row groups as blocks.
                    // An unknown keyword, for example `inline-block`, lays out as inline.
                    style.display = match k.as_str() {
                        "none" => Display::None,
                        "block" | "list-item" | "flex" | "grid" | "flow-root" | "table-caption"
                        | "table-row-group" | "table-header-group" | "table-footer-group" => {
                            Display::Block
                        }
                        "table" | "inline-table" => Display::Table,
                        "table-row" => Display::TableRow,
                        "table-cell" => Display::TableCell,
                        _ => Display::Inline,
                    };
                }
            }
            "color" => {
                if let Value::Color(c) = value {
                    style.color = *c;
                }
            }
            "background-color" => {
                if let Value::Color(c) = value {
                    style.background_color = *c;
                }
            }
            "font-weight" => {
                // Weights go from 100 (thin) to 900 (black). 400 is normal and 700 is bold.
                // We have one bold font, so 600 and more count as bold. `bolder` and
                // `lighter` are relative to the parent, but we treat them as absolute.
                style.bold = match value {
                    Value::Keyword(k) => matches!(k.as_str(), "bold" | "bolder"),
                    Value::Number(n) => *n >= 600.0,
                    _ => style.bold,
                }
            }
            "font-style" => {
                if let Value::Keyword(k) = value {
                    style.italic = k == "italic" || k == "oblique";
                }
            }
            "text-align" => {
                if let Value::Keyword(k) = value {
                    // `end` is the right side for left-to-right text, the only direction
                    // that we support. `start` and `justify` give left.
                    style.text_align = match k.as_str() {
                        "center" => TextAlign::Center,
                        "right" | "end" => TextAlign::Right,
                        _ => TextAlign::Left,
                    };
                }
            }
            "white-space" => {
                if let Value::Keyword(k) = value {
                    // `pre`, `pre-wrap`, `pre-line`, and `break-spaces` all keep the line
                    // breaks of the source. We treat them all as `pre`.
                    style.pre = k.starts_with("pre") || k == "break-spaces";
                }
            }
            "text-decoration" => {
                if let Value::Keyword(k) = value {
                    style.underline = k == "underline";
                }
            }
            // A value that `length` does not know keeps the earlier value.
            "width" => style.width = length(value, em).unwrap_or(style.width),
            "height" => style.height = length(value, em).unwrap_or(style.height),
            "max-width" => style.max_width = length(value, em).unwrap_or(style.max_width),
            _ => {
                // Properties with one value for each side: margin-top, border-left-width, ...
                let Some((prop, side)) = split_side(name) else {
                    continue;
                };
                match prop {
                    "margin" => {
                        style.margin[side] = length(value, em).unwrap_or(style.margin[side])
                    }
                    "padding" => {
                        style.padding[side] = length(value, em).unwrap_or(style.padding[side])
                    }
                    "border-width" => {
                        if let Some(px) = border_width_px(value, em) {
                            border_width[side] = px;
                        }
                    }
                    "border-style" => {
                        if let Value::Keyword(k) = value {
                            border_style[side] = k != "none" && k != "hidden";
                        }
                    }
                    // `currentcolor` is a keyword, not a `Color`, so it leaves `None` here.
                    "border-color" => {
                        if let Value::Color(c) = value {
                            border_color[side] = Some(*c);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for side in 0..4 {
        // A border with no visible style has no width, whatever `border-width` says.
        style.border_width[side] = if border_style[side] {
            border_width[side]
        } else {
            0.0
        };
        // The initial border color is `currentcolor`: the text color of the element.
        style.border_color[side] = border_color[side].unwrap_or(style.color);
    }
    style
}

/// Splits "margin-top" into ("margin", 0) and "border-left-width" into ("border-width", 3).
///
/// The number is the index of the side in `SIDES`. Returns `None` for a property that is
/// not a side longhand, for example "border-collapse".
fn split_side(name: &str) -> Option<(&'static str, usize)> {
    let side_index = |side: &str| SIDES.iter().position(|s| *s == side);
    if let Some(side) = name.strip_prefix("margin-") {
        return Some(("margin", side_index(side)?));
    }
    if let Some(side) = name.strip_prefix("padding-") {
        return Some(("padding", side_index(side)?));
    }
    // A border longhand has the form "border-<side>-<part>".
    let (side, part) = name.strip_prefix("border-")?.split_once('-')?;
    let prop = match part {
        "width" => "border-width",
        "style" => "border-style",
        "color" => "border-color",
        _ => return None,
    };
    Some((prop, side_index(side)?))
}

/// Converts a length value in a media query to pixels. There, `em` is the initial font size.
///
/// A media query has no element, so it has no element font size. Returns `None` for a
/// percentage, `auto`, or a value that is not a length.
pub(super) fn media_px(value: &Value) -> Option<f32> {
    match length(value, ROOT_FONT_SIZE)? {
        Length::Px(px) => Some(px),
        _ => None,
    }
}

/// Converts a length value to a `Length`. `em` is the font size of the element.
///
/// Returns `None` for a value that is not a length, for example a color.
fn length(value: &Value, em: f32) -> Option<Length> {
    match value {
        Value::Length(n, unit) => Some(Length::Px(n * unit_px(*unit, em))),
        // Keep the percentage: layout knows the width of the containing block.
        Value::Percentage(p) => Some(Length::Percent(*p)),
        Value::Number(n) if *n == 0.0 => Some(Length::Px(0.0)), // "0" needs no unit.
        // `none` is the "no maximum" value of `max-width`. We store it as `Auto`.
        Value::Keyword(k) if k == "auto" || k == "none" => Some(Length::Auto),
        _ => None, // For example `calc(...)` or `25vh`: we do not support it.
    }
}

/// The number of pixels in one `unit`.
///
/// `em` is the font size that `em` refers to: the element font size for most properties,
/// and the parent font size for `font-size`.
fn unit_px(unit: Unit, em: f32) -> f32 {
    match unit {
        Unit::Px => 1.0,
        Unit::Em => em,
        Unit::Rem => ROOT_FONT_SIZE,
        Unit::Pt => 96.0 / 72.0, // CSS defines 1 inch as 96px and as 72pt.
    }
}

/// Converts a `border-width` value to pixels. `em` is the font size of the element.
///
/// The keywords `thin`, `medium`, and `thick` have the sizes that browsers use: 1px, 3px,
/// and 5px. Returns `None` for a percentage or a value that is not a length.
fn border_width_px(value: &Value, em: f32) -> Option<f32> {
    match value {
        Value::Keyword(k) => match k.as_str() {
            "thin" => Some(1.0),
            "medium" => Some(3.0),
            "thick" => Some(5.0),
            _ => None,
        },
        _ => match length(value, em)? {
            Length::Px(px) => Some(px),
            _ => None,
        },
    }
}

/// Computes `font-size`. `em` and `%` are relative to the font size of the parent.
///
/// The parent is the reference because the element font size is the value that we compute.
/// `font-size: 2em` means "two times the parent font size". Returns the size in pixels.
fn font_size(values: &[Value], parent: f32) -> Option<f32> {
    match values {
        [Value::Length(n, unit)] => Some(n * unit_px(*unit, parent)),
        [Value::Percentage(p)] => Some(parent * p / 100.0),
        [Value::Keyword(k)] => font_size_keyword(k, parent),
        _ => None,
    }
}

/// Returns the size in pixels of a font size keyword, or `None` for another word.
///
/// The absolute keywords use the sizes of the CSS Fonts specification for a 16px `medium`.
/// `smaller` and `larger` are relative to `parent`, with the factor 1.2 that browsers use.
fn font_size_keyword(keyword: &str, parent: f32) -> Option<f32> {
    Some(match keyword {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "smaller" => parent / 1.2,
        "larger" => parent * 1.2,
        _ => return None,
    })
}
