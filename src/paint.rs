//! Paint: layout tree in, pixels out.
//!
//! ```text
//! layout tree  --build_display_list-->  display list  --draw-->  canvas pixels
//! ```
//!
//! Paint has two steps:
//! 1. Make a display list: a flat list of drawing commands, in the order to draw them.
//!    Later commands draw over earlier ones.
//! 2. Run the commands on the canvas.
//!
//! The list keeps the two steps apart. The first step knows CSS boxes, but not pixels.
//! The second step knows pixels, but not CSS. Real browsers use the same split: the
//! list can go to another thread or to the GPU.
//!
//! Paint order: the canvas has no layers. A pixel keeps the color of the last command that
//! draws on it. So the order of the commands is the stacking order. In this step, each box
//! paints its text, then its child boxes. CSS 2.1 Appendix E gives the full order, with
//! backgrounds, borders, floats, positioned boxes, and `z-index`.
//!
//! Clipping: the page is usually taller than the window. Text that starts below the window
//! is skipped. The canvas clips the glyphs that are partly outside it. There is no
//! scrolling yet, so the lower part of a long page does not show.
//!
//! Device pixels: layout is in CSS pixels. The screen has device pixels. On a "Retina"
//! screen the scale factor is 2, so a 10px box covers 20 device pixels. `draw` multiplies
//! each position and size by the scale factor, and draws text at a larger font size. So
//! text is sharp, not a small image made larger.
//!
//! Real browsers do more here. They split the page into layers and tiles, rasterize the
//! tiles on other threads or on the GPU, and redraw only the parts that change. This toy
//! draws the full window again for each frame, on one thread.

use std::fmt;

use crate::canvas::{Canvas, Fonts, WHITE};
use crate::css::Color;
use crate::layout::{FontStyle, LayoutBox};

/// A drawing command. It borrows the text from the layout tree, so a new list for each
/// frame copies no text.
///
/// All positions and sizes are in CSS pixels, in page coordinates. `draw` converts them to
/// device pixels.
#[derive(Debug, Clone)]
pub enum DisplayCommand<'a> {
    /// Draw one run of text. `(x, y)` is the top-left corner.
    Text {
        x: f32,
        y: f32,
        text: &'a str,
        font: FontStyle,
        color: Color,
    },
}

/// Makes the display list for a layout tree.
///
/// The list is in paint order: the first command is at the back, the last is at the front.
pub fn build_display_list(root: &LayoutBox) -> Vec<DisplayCommand<'_>> {
    let mut list = Vec::new();
    paint_box(root, &mut list);
    list
}

/// Adds the commands for box `b` and all its descendants to `list`, in paint order.
fn paint_box<'a>(b: &'a LayoutBox, list: &mut Vec<DisplayCommand<'a>>) {
    // 1. Text: one command for each text fragment of each line.
    for f in b.lines.iter().flat_map(|line| &line.fragments) {
        list.push(DisplayCommand::Text {
            x: f.x,
            y: f.y,
            text: &f.text,
            font: f.font,
            color: f.color,
        });
    }

    // 2. Children, in tree order: a later sibling paints over an earlier one.
    for child in &b.children {
        paint_box(child, list);
    }
}

/// Draws the page into `canvas`. Layout is in CSS pixels; `scale` converts to device pixels.
///
/// The conversion for each point: `device = css * scale`. Example: with scale 2, a box at
/// CSS y = 10 goes to device y = 20.
pub fn draw(canvas: &mut Canvas, fonts: &mut Fonts, root: &LayoutBox, scale: f32) {
    // Start the frame with a white background.
    canvas.clear(WHITE);
    // The canvas height in device pixels. Text that starts below it is not drawn.
    let h = canvas.height as f32;

    // Run the commands in list order, so later commands draw over earlier ones.
    for command in build_display_list(root) {
        match command {
            DisplayCommand::Text {
                x,
                y,
                text,
                font,
                color,
            } => {
                // No scrolling yet: skip what is below the window.
                if y * scale > h {
                    continue;
                }
                // The font size scales too. The canvas rasterizes the glyphs at the device
                // size, so the edges are sharp on a high-density screen.
                canvas.draw_text(
                    fonts.get(font.bold, font.italic),
                    (x * scale, y * scale),
                    text,
                    font.size * scale,
                    pixel(color),
                    color.a,
                );
            }
        }
    }
}

/// Converts a CSS color to a canvas pixel value (`0x00RRGGBB`). The alpha goes separately.
///
/// Example: `rgb(255, 128, 0)` becomes `0x00FF8000`. Each channel takes 8 bits; the shifts
/// put red in bits 16 to 23, green in bits 8 to 15, and blue in bits 0 to 7.
fn pixel(c: Color) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

/// One command on each line. `--dump-paint` uses this.
///
/// ```text
/// text  "Hi"  x=11 y=29.4  16px  rgb(0 0 0)
/// ```
impl fmt::Display for DisplayCommand<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DisplayCommand::Text {
                x,
                y,
                text,
                font,
                color,
            } => write!(
                f,
                "text  {text:?}  x={} y={}  {}px{}{}  {color}",
                crate::layout::r1(*x),
                crate::layout::r1(*y),
                crate::layout::r1(font.size),
                if font.bold { " bold" } else { "" },
                if font.italic { " italic" } else { "" },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css;
    use crate::layout::layout_document;
    use crate::style::{self, Origin};

    /// Runs the full pipeline on `html` and returns the layout tree. `build_display_list`
    /// gives its display list.
    fn paint(html: &str, author_css: &str) -> LayoutBox {
        let document = crate::html::parse(html);
        let ua = style::user_agent_stylesheet();
        let author = css::parse(author_css);
        let styled = style::style_tree(
            &document,
            &[(Origin::UserAgent, &ua), (Origin::Author, &author)],
        );
        let mut fonts = Fonts::load().unwrap();
        layout_document(&styled, &mut fonts, 800.0)
    }

    /// Makes an opaque color from its red, green, and blue values.
    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    // A text command has the position of its text fragment, inside the padding of its box.
    #[test]
    fn text_is_at_its_layout_position() {
        let layout = paint("<div>Hi</div>", "body { margin: 0 } div { padding: 3px }");
        let list = build_display_list(&layout);
        // The text is the last command. It starts inside the 3px padding.
        let DisplayCommand::Text { x, text, .. } = list.last().unwrap();
        assert_eq!((*text, *x), ("Hi", 3.0));
    }

    // A link gets the user-agent link color.
    #[test]
    fn link_is_blue() {
        let layout = paint("<a href=x>link</a>", "");
        let list = build_display_list(&layout);
        let link_blue = rgb(0, 0, 0xee);
        assert!(list.iter().any(|c| matches!(c,
            DisplayCommand::Text { text, color, .. } if *text == "link" && *color == link_blue)));
    }

    // The text command carries the color that the text inherits from an ancestor.
    #[test]
    fn text_color_is_inherited() {
        let layout = paint("<div><p>t</p></div>", "div { color: #123456 }");
        let list = build_display_list(&layout);
        assert!(list.iter().any(|c| matches!(c,
            DisplayCommand::Text { color, .. } if *color == rgb(0x12, 0x34, 0x56))));
    }
}
