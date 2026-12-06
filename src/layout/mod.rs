//! Layout: give each box a position and a size.
//!
//! ```text
//! style tree  --layout-->  layout tree (boxes with x, y, width, height)
//! ```
//!
//! The style tree tells what each element looks like: its font, its color, its margins.
//! It does not tell where the element goes on the page. Layout computes that. Its input is
//! the style tree and the width of the window. Its output is the layout tree: one box for
//! each visible element, with a position and a size. Paint reads the layout tree and draws it.
//!
//! The coordinate system: the origin `(0, 0)` is the top-left corner of the page. x grows
//! to the right. y grows down, so a box lower on the page has a larger y. The page can be
//! taller than the window. Scrolling moves the page up, and it does not change the layout.
//!
//! All values are in CSS pixels. A CSS pixel is a unit of length, not one dot on the
//! screen. A "Retina" screen has two device pixels for each CSS pixel in each direction.
//! The renderer multiplies all values by the display scale. So layout does not change
//! when the window moves to a screen with a different scale.
//!
//! A real browser does layout in the same way, but it supports many more layout modes:
//! floats, positioned boxes, flexbox, grid, multi-column text, and writing modes from right
//! to left or from top to bottom. It also lays out again only the parts of the page that
//! change. This toy does a full layout each time, and supports block, inline, and table
//! layout only.
//!
//! CSS has two main kinds of layout:
//!
//! - Block layout (`block.rs`). Block boxes stack from top to bottom. Each box is
//!   as wide as its container, less its margins, borders, and padding. Its height
//!   comes from its content.
//! - Inline layout (`inline.rs`). Text and inline elements (`<span>`, `<a>`, `<b>`)
//!   flow from left to right in lines. When a word does not fit, a new line starts.
//!
//! A block can contain blocks and inline content together:
//!
//! ```text
//! <div>Some text <p>A paragraph</p> more text</div>
//! ```
//!
//! Layout puts each run of inline content in an anonymous block box. Then each
//! block contains only blocks, or only lines.
//!
//! - Table layout (`table.rs`). Cells sit side by side in rows, and the cells of one
//!   column have one width. The table chooses the column widths from the content.
//!
//! The box model: each block box has four nested areas.
//!
//! ```text
//! ┌──────────── margin ────────────┐
//! │ ┌────────── border ──────────┐ │
//! │ │ ┌──────── padding ───────┐ │ │
//! │ │ │        content         │ │ │
//! │ │ └────────────────────────┘ │ │
//! │ └────────────────────────────┘ │
//! └────────────────────────────────┘
//! ```
//!
//! The content area holds the text and the child boxes. The padding is space between the
//! content and the border; the background color fills it. The border is a line around the
//! padding. The margin is clear space outside the border, between this box and its
//! neighbors. A `LayoutBox` keeps the content rectangle and the size of the other three
//! edges on each side.
//!
//! Percentages: `width: 50%` is half of the container width. A percentage margin or padding
//! is also relative to the container width, also for the top and bottom edges. `Ctx::resolve`
//! turns a percentage into pixels.
//!
//! Measuring: table layout must know how wide the content of a cell wants to be before it
//! can choose the column widths. It lays out the cell in a special mode (`Measure`) to find
//! out. In this mode, a percentage of the space has no useful value.
//!
//! Hit testing: when the user clicks, the browser must find what is under the mouse
//! pointer. `LayoutBox::link_at` walks the layout tree and returns the link at a point.
//!
//! Fragment scrolling: a URL can end with `#name`. The browser then scrolls to the element
//! with `id="name"`. `LayoutBox::find_id` returns the y position of that element.

mod block;
mod inline;
mod table;

use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use crate::canvas::Fonts;
use crate::css::Color;
use crate::images::Image;
use crate::style::{Length, StyledNode};

pub use block::layout_document;

/// The kind of layout: a real one, or one that table layout uses to measure a cell
/// (see `table::cell_widths`).
///
/// A measuring layout makes a box tree that nobody draws. Table layout reads only the
/// widths of its lines, and then discards it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Measure {
    /// A real layout. Its boxes go to paint.
    No,
    /// The narrowest the content can be: each word on its own line.
    MinContent,
    /// The widest the content wants to be: no line breaks.
    MaxContent,
}

/// The state of one layout of the document.
///
/// All layout functions get this value, so they share the fonts, the measuring mode, and
/// the cache.
struct Ctx<'f> {
    /// The font faces. Inline layout uses them to measure words.
    fonts: &'f mut Fonts,
    /// While table layout measures a cell, the space is not a real width, so a percentage of
    /// it is not useful: a percentage width counts as `auto`, and a percentage margin or
    /// padding counts as 0.
    measure: Measure,
    /// The (min-content, max-content) width of each table cell that was measured, by the
    /// address of its style node. Each measurement lays out the cell and all the tables in
    /// it, so without this cache each level of nested tables doubles the layout time.
    /// The style tree does not change during one layout, so an address names one node.
    cell_widths: HashMap<*const StyledNode, (f32, f32)>,
}

impl Ctx<'_> {
    /// Turns a margin or padding into pixels. A percentage is relative to `cw`, the
    /// container width. `auto` is 0.
    ///
    /// Example: with `cw` = 600, `Percent(10.0)` gives 60 and `Px(8.0)` gives 8.
    /// The caller handles `auto` margins that center a box before it calls this.
    fn resolve(&self, length: Length, cw: f32) -> f32 {
        match length {
            Length::Auto => 0.0,
            Length::Px(px) => px,
            // The measuring space is not a real width (see `Ctx::measure`).
            Length::Percent(_) if self.measure != Measure::No => 0.0,
            Length::Percent(p) => cw * p / 100.0,
        }
    }

    /// A `width` or `max-width` value. While measuring, a percentage counts as `auto`.
    ///
    /// Example: a cell holds `<div style="width: 50%">`. While table layout measures the
    /// cell, the `div` is as wide as its content. In the real layout, it is half the cell.
    fn size(&self, length: Length) -> Length {
        match length {
            Length::Percent(_) if self.measure != Measure::No => Length::Auto,
            l => l,
        }
    }
}

/// A rectangle in CSS pixels. `(x, y)` is the top-left corner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    /// The left edge, from the left edge of the page.
    pub x: f32,
    /// The top edge, from the top of the page. y grows down.
    pub y: f32,
    /// The width, to the right of `x`.
    pub width: f32,
    /// The height, below `y`.
    pub height: f32,
}

impl Rect {
    /// Returns true if the point `(x, y)` is in the rectangle.
    ///
    /// The left and top edges are in the rectangle, the right and bottom edges are not.
    /// So a point on the line between two adjacent rectangles is in one of them only.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// Sizes for the four sides of a box.
///
/// The padding, border, and margin of a box each use one `Edges` value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edges {
    /// The size of the top side, in CSS pixels.
    pub top: f32,
    /// The size of the right side, in CSS pixels.
    pub right: f32,
    /// The size of the bottom side, in CSS pixels.
    pub bottom: f32,
    /// The size of the left side, in CSS pixels.
    pub left: f32,
}

/// What made a layout box.
#[derive(Debug, Clone, PartialEq)]
pub enum BoxKind {
    /// A block box for an element (or for the document). The value is the tag name.
    Block(String),
    /// A box that holds a run of inline content as lines.
    ///
    /// No element makes this box. Layout adds it when a block contains blocks and text
    /// together, so that each block holds only blocks or only lines (an "anonymous box").
    Anonymous,
}

/// One box of the layout tree. It owns its data, so it does not borrow the DOM or the style tree.
///
/// So the browser can keep the layout tree after it discards the DOM and the style tree.
#[derive(Debug, Clone)]
pub struct LayoutBox {
    /// What made the box: an element, or inline content.
    pub kind: BoxKind,
    /// The `id` attribute of the element. A link to `#id` scrolls to this box.
    pub id: Option<String>,
    /// The content area. The padding, border, and margin are outside it.
    pub content: Rect,
    /// The space between the content and the border, on each side.
    pub padding: Edges,
    /// The width of the border line on each side.
    pub border: Edges,
    /// The clear space outside the border, on each side.
    pub margin: Edges,
    /// The child boxes, from top to bottom.
    pub children: Vec<LayoutBox>,
    /// Only anonymous boxes have lines.
    pub lines: Vec<Line>,
    /// Paint data from the style: the background fills the border box.
    pub background: Color,
    /// One color for each side: top, right, bottom, left.
    pub border_color: [Color; 4],
}

/// One line of inline content.
///
/// Inline layout makes one `Line` for each row of text (a "line box" in CSS).
#[derive(Debug, Clone)]
pub struct Line {
    /// The area of the line: the full width of the container, as high as its tallest item.
    pub rect: Rect,
    /// The runs of text in the line, from left to right.
    pub fragments: Vec<Fragment>,
    /// The images in the line, from left to right.
    pub images: Vec<ImageFragment>,
}

/// An image in a line. Its bottom sits on the baseline, like the bottom of a letter.
#[derive(Debug, Clone)]
pub struct ImageFragment {
    /// The area that the image fills, in CSS pixels. Paint scales the image to this size.
    pub rect: Rect,
    /// The decoded pixels. `Rc` shares one copy between the style tree and the layout tree.
    pub image: Rc<Image>,
    /// The `href` of the link that contains the image, if any. A click on the image follows it.
    pub link: Option<String>,
}

/// A run of text with one font, at one position in a line.
///
/// Inline layout joins adjacent words with the same style into one fragment.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment {
    /// The text to draw. It contains no line break.
    pub text: String,
    /// The left edge of the text.
    pub x: f32,
    /// The top of the text.
    pub y: f32,
    /// The width of the text, from the advance widths of its glyphs.
    pub width: f32,
    /// The y position of the baseline: the line that the letters sit on.
    pub baseline: f32,
    /// The font face and size of the text.
    pub font: FontStyle,
    /// The text color.
    pub color: Color,
    /// True for `text-decoration: underline`. Paint draws a line below the text.
    pub underline: bool,
    /// The `href` of the link that contains this text, if any.
    pub link: Option<String>,
}

/// The font properties that change glyph shapes and widths.
///
/// A glyph is the shape that a font draws for one character. The same word has a different
/// width in a bold face or at a larger size, so layout keeps these values with each fragment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontStyle {
    /// The font size in CSS pixels: the `font-size` property.
    pub size: f32,
    /// True for the bold face.
    pub bold: bool,
    /// True for the italic face.
    pub italic: bool,
}

impl LayoutBox {
    /// Makes an empty box of the kind `kind`, at `(0, 0)`, with no size and no edges.
    /// The background is transparent. The caller sets the other fields.
    fn new(kind: BoxKind) -> LayoutBox {
        LayoutBox {
            kind,
            id: None,
            content: Rect::default(),
            padding: Edges::default(),
            border: Edges::default(),
            margin: Edges::default(),
            children: Vec::new(),
            lines: Vec::new(),
            background: Color::TRANSPARENT,
            border_color: [Color::BLACK; 4],
        }
    }

    /// The content area plus the padding and border.
    ///
    /// Paint fills this rectangle with the background, and draws the borders at its edges.
    pub fn border_box(&self) -> Rect {
        let c = self.content;
        let (p, b) = (self.padding, self.border);
        // Move the corner up and to the left by the left and top edges. Add the edges of
        // both sides to the size.
        Rect {
            x: c.x - p.left - b.left,
            y: c.y - p.top - b.top,
            width: c.width + p.left + p.right + b.left + b.right,
            height: c.height + p.top + p.bottom + b.top + b.bottom,
        }
    }

    /// Returns the link at the point `(x, y)`, if a linked text fragment covers it.
    /// The browser uses this for clicks and for the mouse pointer shape.
    ///
    /// This is hit testing: find the item at a point. `(x, y)` is in page coordinates, so
    /// the caller adds the scroll offset to the mouse position first. The search walks the
    /// tree depth first, and returns the first match.
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        for line in &self.lines {
            // A line covers a horizontal band. Skip the lines above and below the point.
            if y < line.rect.y || y >= line.rect.y + line.rect.height {
                continue;
            }
            // In the band, only x decides. So the full height of the line is clickable,
            // also above a small word.
            for f in &line.fragments {
                if x >= f.x && x < f.x + f.width {
                    return f.link.as_deref();
                }
            }
            for i in &line.images {
                if i.rect.contains(x, y) {
                    return i.link.as_deref();
                }
            }
        }
        self.children.iter().find_map(|c| c.link_at(x, y))
    }

    /// Returns the top of the border box of the box with `id`, if there is one.
    ///
    /// The browser scrolls to this y position for a URL that ends with `#id`.
    /// If two elements have the same id, the first in tree order wins, as in HTML.
    pub fn find_id(&self, id: &str) -> Option<f32> {
        if self.id.as_deref() == Some(id) {
            return Some(self.border_box().y);
        }
        self.children.iter().find_map(|c| c.find_id(id))
    }

    /// Returns the tree as indented text, with the position and size of each box,
    /// line, and text fragment. `--dump-layout` uses this.
    ///
    /// ```text
    /// #document  x=0 y=0 w=1024 h=34.4
    ///   <html>  x=0 y=0 w=1024 h=34.4
    ///     <body>  x=8 y=8 w=1008 h=18.4
    ///       anonymous  x=8 y=8 w=1008 h=18.4
    ///         line  x=8 y=8 w=1008 h=18.4
    ///           "Hello"  x=8 y=8 w=36.5  16px
    /// ```
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(&mut out, 0);
        out
    }

    /// Writes this box and its children to `out`, indented two spaces for each level of
    /// `depth`.
    fn dump_into(&self, out: &mut String, depth: usize) {
        let indent = "  ".repeat(depth);
        // `#document` is not a tag, so it shows without angle brackets.
        let name = match &self.kind {
            BoxKind::Block(tag) if tag.starts_with('#') => tag.clone(),
            BoxKind::Block(tag) => format!("<{tag}>"),
            BoxKind::Anonymous => "anonymous".to_string(),
        };
        // Writing to a `String` cannot fail, so the result is ignored.
        let _ = writeln!(out, "{indent}{name}  {}", self.content);
        for line in &self.lines {
            let _ = writeln!(out, "{indent}  line  {}", line.rect);
            for f in &line.fragments {
                let _ = writeln!(
                    out,
                    "{indent}    {:?}  x={} y={} w={}  {}px{}{}{}",
                    f.text,
                    r1(f.x),
                    r1(f.y),
                    r1(f.width),
                    r1(f.font.size),
                    if f.font.bold { " bold" } else { "" },
                    if f.font.italic { " italic" } else { "" },
                    f.link
                        .as_ref()
                        .map_or(String::new(), |l| format!("  -> {l}")),
                );
            }
            for i in &line.images {
                let _ = writeln!(out, "{indent}    image {:?}  {}", i.image, i.rect);
            }
        }
        for child in &self.children {
            child.dump_into(out, depth + 1);
        }
    }
}

/// Shows a rectangle as `x=8 y=8 w=784 h=18`, with one decimal place at most.
impl std::fmt::Display for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "x={} y={} w={} h={}",
            r1(self.x),
            r1(self.y),
            r1(self.width),
            r1(self.height)
        )
    }
}

/// Rounds to one decimal place, for short dump output.
///
/// Example: `r1(36.666)` is `36.7`. Font metrics give long fractions, which make dumps
/// hard to read and make tests depend on small float errors.
pub(crate) fn r1(x: f32) -> f32 {
    (x * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests;
