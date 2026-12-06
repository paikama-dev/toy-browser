//! Paint: layout tree in, pixels out.
//!
//! ```text
//! layout tree  --build_display_list-->  display list  --draw-->  canvas pixels
//! ```
//!
//! Paint has two steps:
//! 1. Make a display list: a flat list of drawing commands, in the order to draw them.
//!    Later commands draw over earlier ones, so each box paints its background first,
//!    then its borders, then its content.
//! 2. Run the commands on the canvas.
//!
//! The list keeps the two steps apart. The first step knows CSS boxes, but not pixels.
//! The second step knows pixels, but not CSS. Real browsers use the same split: the
//! list can go to another thread or to the GPU.
//!
//! Paint order: the canvas has no layers. A pixel keeps the color of the last command that
//! draws on it. So the order of the commands is the stacking order. For each box: the
//! background, then the four borders, then the text with its underlines, then the images,
//! then the child boxes. CSS 2.1 Appendix E gives the full order, with floats, positioned
//! boxes, and `z-index`. This toy has none of these.
//!
//! The canvas background: the area outside all boxes also needs a color. CSS takes it from
//! the `<html>` element, or else from `<body>`. So `body { background: navy }` colors the
//! full window.
//!
//! Scrolling and clipping: the page is usually taller than the window. A scroll offset moves
//! the page up. Commands that are fully above or below the window are skipped, so a long
//! page draws only what shows. The canvas clips the commands that are partly outside it.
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
use crate::images::Image;
use crate::layout::{BoxKind, FontStyle, LayoutBox, Rect};

/// A drawing command. It borrows the text and images from the layout tree, so a new list
/// for each frame copies no text.
///
/// All positions and sizes are in CSS pixels, in page coordinates. `draw` converts them to
/// device pixels.
#[derive(Debug, Clone)]
pub enum DisplayCommand<'a> {
    /// Fill a rectangle with one color: backgrounds, borders, and underlines.
    FillRect { rect: Rect, color: Color },
    /// Draw an image, scaled to fill `rect`.
    Image { rect: Rect, image: &'a Image },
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
    let border_box = b.border_box();

    // 1. Background. It fills the border box: the borders draw on top of it.
    // A fully transparent background draws nothing, so it gets no command.
    if b.background.a > 0 {
        list.push(DisplayCommand::FillRect {
            rect: border_box,
            color: b.background,
        });
    }

    // 2. Borders: one rectangle for each side.
    let Rect {
        x,
        y,
        width,
        height,
    } = border_box;
    let e = b.border;
    // The top and bottom sides cover the full width, and the left and right sides cover the
    // full height. So the corners are drawn two times. With one color, that does not show.
    let sides = [
        (x, y, width, e.top),                        // top
        (x + width - e.right, y, e.right, height),   // right
        (x, y + height - e.bottom, width, e.bottom), // bottom
        (x, y, e.left, height),                      // left
    ];
    // `border_color` is in the same order as `sides`: top, right, bottom, left.
    for ((x, y, width, height), color) in sides.into_iter().zip(b.border_color) {
        if width > 0.0 && height > 0.0 && color.a > 0 {
            list.push(DisplayCommand::FillRect {
                rect: Rect {
                    x,
                    y,
                    width,
                    height,
                },
                color,
            });
        }
    }

    // 3. Text, with its underline.
    for f in b.lines.iter().flat_map(|line| &line.fragments) {
        list.push(DisplayCommand::Text {
            x: f.x,
            y: f.y,
            text: &f.text,
            font: f.font,
            color: f.color,
        });
        if f.underline {
            // The underline is a thin rectangle a little below the baseline.
            // Its offset and thickness grow with the font size. Real fonts give these values
            // in their metrics; the factors 0.1 and 0.07 are close to those of Arial.
            // The thickness is at least one CSS pixel, so the line never disappears.
            list.push(DisplayCommand::FillRect {
                rect: Rect {
                    x: f.x,
                    y: f.baseline + f.font.size * 0.1,
                    width: f.width,
                    height: (f.font.size * 0.07).max(1.0),
                },
                color: f.color,
            });
        }
    }

    // Images in lines.
    for i in b.lines.iter().flat_map(|line| &line.images) {
        list.push(DisplayCommand::Image {
            rect: i.rect,
            image: &i.image,
        });
    }

    // 4. Children, in tree order: a later sibling paints over an earlier one.
    for child in &b.children {
        paint_box(child, list);
    }
}

/// Returns the color of the area behind the page.
///
/// CSS gives the background of `<html>` to the full canvas. If `<html>` has no
/// background, the background of `<body>` is used. That is why `body { background: … }`
/// colors the full window, also outside the body margins and below the content.
pub fn canvas_background(root: &LayoutBox) -> Color {
    /// Returns the first child of `b` that is an element with the tag `tag`.
    fn child<'b>(b: &'b LayoutBox, tag: &str) -> Option<&'b LayoutBox> {
        b.children
            .iter()
            .find(|c| matches!(&c.kind, BoxKind::Block(t) if t == tag))
    }
    // The root is the `#document` box. `<html>` is its child, and `<body>` is a child of
    // `<html>`.
    let html = child(root, "html");
    let body = html.and_then(|h| child(h, "body"));
    // Take the first background that is not fully transparent. Without one, the canvas is
    // white, as in browsers.
    [html, body]
        .into_iter()
        .flatten()
        .map(|b| b.background)
        .find(|c| c.a > 0)
        .unwrap_or(Color::WHITE)
}

/// Draws the page into `canvas`. Layout is in CSS pixels; `scale` converts to device pixels.
///
/// `offset_y` (in CSS pixels) moves the page down. The browser uses it to put the page
/// below its address bar, and to scroll: a page scrolled by 100px has an offset 100px smaller.
///
/// The conversion for each point: `device = (css + offset) * scale`. Example: with scale 2
/// and offset 40, a box at CSS y = 10 goes to device y = 100.
pub fn draw(canvas: &mut Canvas, fonts: &mut Fonts, root: &LayoutBox, scale: f32, offset_y: f32) {
    // Fill the full canvas with the canvas background first. All boxes draw on top of it.
    let background = canvas_background(root);
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    if background.a == 255 {
        canvas.clear(pixel(background));
    } else {
        // A partly transparent background blends with white, the color behind the page.
        canvas.clear(WHITE);
        canvas.fill_rect(0.0, 0.0, w, h, pixel(background), background.a);
    }

    // Is the vertical range from `top` to `bottom` (CSS pixels) in the window?
    // The check converts both ends to device pixels and compares them with the canvas
    // height `h`. A command that ends above row 0 or starts below the last row is skipped.
    let visible =
        |top: f32, bottom: f32| (bottom + offset_y) * scale > 0.0 && (top + offset_y) * scale < h;

    // Run the commands in list order, so later commands draw over earlier ones.
    for command in build_display_list(root) {
        match command {
            DisplayCommand::FillRect { rect, color } => {
                if !visible(rect.y, rect.y + rect.height) {
                    continue;
                }
                // Only y gets the offset: the page scrolls vertically only.
                canvas.fill_rect(
                    rect.x * scale,
                    (rect.y + offset_y) * scale,
                    rect.width * scale,
                    rect.height * scale,
                    pixel(color),
                    color.a,
                );
            }
            DisplayCommand::Image { rect, image } => {
                if !visible(rect.y, rect.y + rect.height) {
                    continue;
                }
                canvas.draw_image(
                    rect.x * scale,
                    (rect.y + offset_y) * scale,
                    rect.width * scale,
                    rect.height * scale,
                    image,
                );
            }
            DisplayCommand::Text {
                x,
                y,
                text,
                font,
                color,
            } => {
                // A line of text is never more than about 1.5 times its font size high.
                if !visible(y, y + font.size * 1.5) {
                    continue;
                }
                // The font size scales too. The canvas rasterizes the glyphs at the device
                // size, so the edges are sharp on a high-density screen.
                canvas.draw_text(
                    fonts.get(font.bold, font.italic),
                    (x * scale, (y + offset_y) * scale),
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
/// rect  x=8 y=26.4 w=1008 h=24.4  rgb(255 0 0)
/// text  "Hi"  x=11 y=29.4  16px  rgb(0 0 0)
/// ```
impl fmt::Display for DisplayCommand<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DisplayCommand::FillRect { rect, color } => write!(f, "rect  {rect}  {color}"),
            DisplayCommand::Image { rect, image } => write!(f, "image  {rect}  {image:?}"),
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
    /// gives its display list, and `canvas_background` its background.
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

    /// Returns the rectangle and color of each `FillRect` command, in list order.
    fn rects(list: &[DisplayCommand]) -> Vec<(Rect, Color)> {
        list.iter()
            .filter_map(|c| match c {
                DisplayCommand::FillRect { rect, color } => Some((*rect, *color)),
                _ => None,
            })
            .collect()
    }

    // Paint order: the background comes first, then the four borders, then the text on top.
    #[test]
    fn background_then_borders_then_text() {
        let layout = paint(
            "<div>Hi</div>",
            "body { margin: 0 } div { background: red; border: 2px solid blue; padding: 3px }",
        );
        let list = build_display_list(&layout);
        let r = rects(&list);
        assert_eq!(r.len(), 5, "{list:#?}");
        // The background fills the border box.
        assert_eq!(r[0].1, rgb(255, 0, 0));
        assert_eq!((r[0].0.x, r[0].0.y, r[0].0.width), (0.0, 0.0, 800.0));
        // Four borders, 2px thick, top first.
        assert!(r[1..].iter().all(|(_, c)| *c == rgb(0, 0, 255)));
        assert_eq!((r[1].0.y, r[1].0.height, r[1].0.width), (0.0, 2.0, 800.0));
        assert_eq!((r[2].0.x, r[2].0.width), (798.0, 2.0));
        // The text comes last, inside the border and padding.
        let DisplayCommand::Text { x, text, .. } = list.last().unwrap() else {
            panic!("the last command is not text");
        };
        assert_eq!((*text, *x), ("Hi", 5.0));
    }

    // A link gets the user-agent link color, and its underline is a rectangle of the same color.
    #[test]
    fn link_is_blue_and_underlined() {
        let layout = paint("<a href=x>link</a>", "");
        let list = build_display_list(&layout);
        let link_blue = rgb(0, 0, 0xee);
        assert!(list.iter().any(|c| matches!(c,
            DisplayCommand::Text { text, color, .. } if *text == "link" && *color == link_blue)));
        let underline = rects(&list);
        assert_eq!(underline.len(), 1);
        assert_eq!(underline[0].1, link_blue);
    }

    // The text command carries the color that the text inherits from an ancestor.
    #[test]
    fn text_color_is_inherited() {
        let layout = paint("<div><p>t</p></div>", "div { color: #123456 }");
        let list = build_display_list(&layout);
        assert!(list.iter().any(|c| matches!(c,
            DisplayCommand::Text { color, .. } if *color == rgb(0x12, 0x34, 0x56))));
    }

    // The canvas background comes from `<html>`, else from `<body>`, else it is white.
    #[test]
    fn body_background_colors_the_canvas() {
        let bg = |css: &str| canvas_background(&paint("<p>x", css));
        assert_eq!(bg(""), Color::WHITE);
        assert_eq!(bg("body { background: navy }"), rgb(0, 0, 128));
        // The html background wins over the body background.
        assert_eq!(
            bg("html { background: red } body { background: navy }"),
            rgb(255, 0, 0)
        );
    }

    // `draw` multiplies CSS pixels by the scale factor: a 10px box covers 20 device pixels.
    #[test]
    fn draw_fills_pixels() {
        let document = crate::html::parse("<div></div>");
        let ua = style::user_agent_stylesheet();
        let author = css::parse("body { margin: 0 } div { height: 10px; background: #f00 }");
        let styled = style::style_tree(
            &document,
            &[(Origin::UserAgent, &ua), (Origin::Author, &author)],
        );
        let mut fonts = Fonts::load().unwrap();
        let layout = layout_document(&styled, &mut fonts, 20.0);
        let mut canvas = Canvas::new(40, 40);
        draw(&mut canvas, &mut fonts, &layout, 2.0, 0.0);
        // At scale 2, the 10px high div fills the first 20 pixel rows.
        assert_eq!(canvas.pixels[0], 0x00FF_0000);
        assert_eq!(canvas.pixels[19 * 40 + 39], 0x00FF_0000);
        assert_eq!(canvas.pixels[20 * 40], WHITE);
    }
}
