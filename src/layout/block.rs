//! Block layout: block boxes stack from top to bottom.
//!
//! ```text
//! style node (with children)  --layout_block-->  LayoutBox (content rect, edges, children)
//! ```
//!
//! For each block box:
//! 1. Width. Compute the width and the left and right margins from the width of
//!    the container (CSS 2.1, section 10.3.3).
//! 2. Position. x comes from the container and the left edges. y comes from the
//!    bottom of the previous sibling.
//! 3. Children. Lay out the children inside the content area.
//! 4. Height. The height is the total height of the children, unless CSS sets a height.
//!
//! Width goes from parent to child (top down). Height goes from child to parent
//! (bottom up). That is why one tree walk can do both.
//!
//! Box model: each box has a content area, and padding, border, and margin around it. The
//! CSS `width` property sets the width of the content area only. The padding and border
//! add to it (the `box-sizing: content-box` rule). This toy does not support `box-sizing`.
//!
//! Auto margins: a box with a fixed width and `margin: 0 auto` gets equal left and right
//! margins. So the box is in the center of its container. This is the usual way to center
//! a page column.
//!
//! `max-width`: a box is never wider than its `max-width`. Layout computes the width as
//! usual first. If it is too large, layout computes again with `max-width` as the width.
//!
//! Percentages: a percentage `width`, `margin`, or `padding` is relative to the width of the
//! container. That is also true for the top and bottom margins and padding.
//!
//! Margin collapsing: when two blocks are adjacent in the stack, their vertical margins
//! overlap. The gap is the larger margin, not the sum. Real browsers also collapse the
//! margin of a first or last child with the margin of its parent. This toy does not.
//!
//! Anonymous boxes: a block can contain blocks and text together. Layout puts each run of
//! inline content between two blocks into an anonymous block box. Then a block holds only
//! block boxes, and inline layout handles the text.
//!
//! Real browsers also support floats, `position: absolute`, flexbox, and grid in this
//! stage. This toy supports normal block flow only.

use super::inline::layout_inline;
use super::{BoxKind, LayoutBox, Rect};
use crate::canvas::Fonts;
use crate::html::NodeKind;
use crate::style::{ComputedStyle, Display, Length, StyledNode};

/// Lays out the style tree in a viewport `viewport_width` CSS pixels wide.
///
/// The viewport is the part of the window that shows the page. The result is the root of the
/// layout tree: a `#document` box at `(0, 0)`, as wide as the viewport, as high as the page.
pub fn layout_document(root: &StyledNode, fonts: &mut Fonts, viewport_width: f32) -> LayoutBox {
    // The document box has no edges. Its content area is the full viewport width, and the
    // `<html>` box goes inside it.
    let mut document = LayoutBox::new(BoxKind::Block("#document".to_string()));
    document.content.width = viewport_width;
    layout_children(&mut document, root, fonts);
    document
}

/// Lays out one block box. `container` is the content area of the parent.
/// `top` is the y position of the top of this box's margin.
///
/// The steps follow the module header: width first (top down), then the children, then the
/// height (bottom up).
fn layout_block(node: &StyledNode, container: Rect, top: f32, fonts: &mut Fonts) -> LayoutBox {
    let tag = node.node.tag().unwrap_or("?").to_string();
    let mut b = LayoutBox::new(BoxKind::Block(tag));
    let style = &node.style;

    compute_width(&mut b, style, container.width);

    // Vertical edges. A percentage padding or margin uses the container width, also for
    // top and bottom. An `auto` top or bottom margin is 0.
    let cw = container.width;
    b.margin.top = resolve(style.margin[0], cw);
    b.margin.bottom = resolve(style.margin[2], cw);
    b.padding.top = resolve(style.padding[0], cw);
    b.padding.bottom = resolve(style.padding[2], cw);
    b.border.top = style.border_width[0];
    b.border.bottom = style.border_width[2];
    b.background = style.background_color;
    b.border_color = style.border_color;
    // Keep the `id` attribute. A link to "#id" scrolls to this box.
    b.id = node.node.attr("id").map(str::to_string);

    b.content.x = container.x + b.margin.left + b.border.left + b.padding.left;
    b.content.y = top + b.margin.top + b.border.top + b.padding.top;

    // Lay out the children inside the content area. This also sets the content height.
    layout_children(&mut b, node, fonts);

    // A fixed `height` replaces the height of the children. Content that is taller
    // overflows: it draws below the box. A percentage height counts as `auto`, because the
    // container height is not known yet.
    if let Length::Px(h) = style.height {
        b.content.height = h;
    }
    b
}

/// Computes the content width and the horizontal margins, borders, and padding.
///
/// The seven widths must add up to the container width:
/// margin-left + border-left + padding-left + width + padding-right + border-right + margin-right.
/// An `auto` value takes the space that is left:
/// - `width: auto` uses all the space (auto margins become 0).
/// - With a fixed width, two auto margins share the space. This centers the box.
///
/// Example: a container 1000px wide, `width: 400px; margin: 0 auto`. Each margin is
/// (1000 - 400) / 2 = 300px.
///
/// ```text
/// |<- 300 ->|<------ 400 ------>|<- 300 ->|
/// ```
fn compute_width(b: &mut LayoutBox, style: &ComputedStyle, cw: f32) {
    b.padding.left = resolve(style.padding[3], cw);
    b.padding.right = resolve(style.padding[1], cw);
    b.border.left = style.border_width[3];
    b.border.right = style.border_width[1];
    // The horizontal padding and border. They are never `auto`.
    let edges = b.padding.left + b.padding.right + b.border.left + b.border.right;

    // Solves the equation above for one `width` value. Returns (width, left margin,
    // right margin). It is a closure, because `max-width` solves it a second time.
    let solve = |width: Length| -> (f32, f32, f32) {
        let (ml, mr) = (style.margin[3], style.margin[1]);
        let fixed = |m: Length| resolve(m, cw);
        match width {
            // An auto width fills the space between the margins. A box with an auto width
            // cannot be centered with auto margins: they are 0.
            Length::Auto => {
                let (l, r) = (fixed(ml), fixed(mr));
                ((cw - l - r - edges).max(0.0), l, r)
            }
            _ => {
                let w = resolve(width, cw);
                // The space that the margins must fill. It is negative if the box is wider
                // than its container.
                let remaining = cw - w - edges;
                match (ml, mr) {
                    // Two auto margins split the space in two equal parts. A box that is too
                    // wide gets margins of 0 and overflows on the right.
                    (Length::Auto, Length::Auto) => {
                        let half = (remaining / 2.0).max(0.0);
                        (w, half, half)
                    }
                    // Only the left margin is auto: it pushes the box to the right edge.
                    (Length::Auto, _) => (w, (remaining - fixed(mr)).max(0.0), fixed(mr)),
                    // The right margin takes what is left (the box is "over-constrained").
                    (_, _) => (w, fixed(ml), remaining - fixed(ml)),
                }
            }
        }
    };

    let (mut width, mut left, mut right) = solve(style.width);
    // `max-width`: if the width is too large, do it again with the maximum as the width.
    // `max-width: none` is `Auto` here, so the pattern skips it.
    if let Length::Px(_) | Length::Percent(_) = style.max_width {
        let max = resolve(style.max_width, cw);
        if width > max {
            (width, left, right) = solve(Length::Px(max));
        }
    }
    b.content.width = width;
    b.margin.left = left;
    b.margin.right = right;
}

/// Turns a `Length` into pixels. A percentage is relative to `cw`, the container width.
fn resolve(length: Length, cw: f32) -> f32 {
    match length {
        Length::Auto => 0.0,
        Length::Px(px) => px,
        Length::Percent(p) => cw * p / 100.0,
    }
}

/// Lays out the children of `node` in the content area of `b`, and sets the content height.
///
/// Block children go into the stack one by one. Inline children wait in a run. A block
/// child, or the end of the children, ends the run: the run becomes one anonymous box.
///
/// ```text
/// <div>Some text <p>A paragraph</p> more text</div>
///
/// div
/// ├── anonymous   "Some text"
/// ├── p           "A paragraph"
/// └── anonymous   "more text"
/// ```
fn layout_children(b: &mut LayoutBox, node: &StyledNode, fonts: &mut Fonts) {
    let mut stack = Stack {
        content: b.content,
        bottom: 0.0,
        margin: 0.0,
    };
    // The inline nodes that wait for the next anonymous box.
    let mut inline_run: Vec<&StyledNode> = Vec::new();

    // An image with `display: block` has no children. Its content is the image itself.
    if node.node.tag() == Some("img") {
        inline_run.push(node);
        stack.add_inline_run(b, &mut inline_run, &node.style, fonts);
        b.content.height = stack.bottom;
        return;
    }

    for child in &node.children {
        if is_block(child) {
            // A block ends the inline run before it, so the text stays in document order.
            stack.add_inline_run(b, &mut inline_run, &node.style, fonts);
            stack.add_block(b, child, fonts);
        } else {
            inline_run.push(child);
        }
    }
    // The inline content after the last block.
    stack.add_inline_run(b, &mut inline_run, &node.style, fonts);

    // The margin of the last child stays inside the parent. (Browsers can also
    // collapse it with the parent margin. We do not do that.)
    b.content.height = stack.bottom + stack.margin;
}

/// The state of a vertical stack of boxes.
///
/// Each new box goes below the last one. The stack keeps the bottom margin of the last box
/// apart from its bottom edge, so that the next box can collapse the two margins.
struct Stack {
    /// The content area of the parent box. The children go inside it.
    content: Rect,
    /// The bottom of the last border box, relative to the top of the content area.
    bottom: f32,
    /// The bottom margin of the last box.
    margin: f32,
}

impl Stack {
    /// Lays out the block `child` below the last box, and adds it to the children of `b`.
    fn add_block(&mut self, b: &mut LayoutBox, child: &StyledNode, fonts: &mut Fonts) {
        // Margin collapsing: the vertical margins of two adjacent blocks overlap. The gap
        // between two paragraphs with `margin: 16px 0` is 16px, not 32px.
        let margin_top = resolve(child.style.margin[0], self.content.width);
        let gap = collapse(self.margin, margin_top);
        // `top` is the top of the child's margin. The layout adds `margin_top` again, so
        // subtract it here. Then the border box starts `gap` below the last border box.
        let top = self.content.y + self.bottom + gap - margin_top;

        let child_box = layout_block(child, self.content, top, fonts);
        // The next box goes below this one. Keep its bottom margin for the next collapse.
        let border_box = child_box.border_box();
        self.bottom = border_box.y + border_box.height - self.content.y;
        self.margin = child_box.margin.bottom;
        b.children.push(child_box);
    }

    /// Lays out the waiting inline content as lines in an anonymous box.
    ///
    /// `parent_style` gives `text-align`: the property is on the block, and it applies to the
    /// lines inside it. The function empties `run`.
    fn add_inline_run(
        &mut self,
        b: &mut LayoutBox,
        run: &mut Vec<&StyledNode>,
        parent_style: &ComputedStyle,
        fonts: &mut Fonts,
    ) {
        if run.is_empty() {
            return;
        }
        // An anonymous box has no margin, so nothing collapses: the lines start after the
        // full bottom margin of the last block.
        let top = self.content.y + self.bottom + self.margin;
        let anonymous = layout_inline(
            run,
            parent_style.text_align,
            self.content.x,
            top,
            self.content.width,
            fonts,
        );
        run.clear();
        // A run with only whitespace makes no lines, and takes no space.
        if let Some(anonymous) = anonymous {
            self.bottom = anonymous.content.y + anonymous.content.height - self.content.y;
            self.margin = 0.0;
            b.children.push(anonymous);
        }
    }
}

/// The gap between two adjacent vertical margins.
/// Two positive margins: the larger one. Two negative margins: the more negative one.
/// One of each: their sum.
///
/// Examples: `collapse(16.0, 24.0)` is 24, `collapse(-5.0, -10.0)` is -10, and
/// `collapse(20.0, -5.0)` is 15 (CSS 2.1, section 8.3.1).
fn collapse(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 {
        a.max(b)
    } else if a < 0.0 && b < 0.0 {
        a.min(b)
    } else {
        a + b
    }
}

/// Returns true if `node` takes part in block layout.
///
/// An inline element that contains a block, for example `<a><div>...</div></a>`,
/// also counts as a block. CSS splits the inline element around the block. We
/// make it a block, which gives almost the same result.
fn is_block(node: &StyledNode) -> bool {
    match node.node.kind {
        NodeKind::Element(_) => {
            // A block element, or an inline element with a block descendant.
            node.style.display == Display::Block || node.children.iter().any(is_block)
        }
        // A text node is always inline content. (The style tree has no comment nodes.)
        _ => false,
    }
}
