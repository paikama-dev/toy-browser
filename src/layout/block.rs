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
//! stage. This toy supports normal block flow and tables only.

use std::collections::HashMap;

use super::inline::layout_inline;
use super::table::layout_table;
use super::{BoxKind, Ctx, Edges, LayoutBox, Measure, Rect};
use crate::canvas::Fonts;
use crate::html::NodeKind;
use crate::style::{ComputedStyle, Display, Length, StyledNode};

/// Lays out the style tree in a viewport `viewport_width` CSS pixels wide.
///
/// The viewport is the part of the window that shows the page. The result is the root of the
/// layout tree: a `#document` box at `(0, 0)`, as wide as the viewport, as high as the page.
pub fn layout_document(root: &StyledNode, fonts: &mut Fonts, viewport_width: f32) -> LayoutBox {
    let mut ctx = Ctx {
        fonts,
        measure: Measure::No,
        cell_widths: HashMap::new(),
    };
    // The document box has no edges. Its content area is the full viewport width, and the
    // `<html>` box goes inside it.
    let mut document = LayoutBox::new(BoxKind::Block("#document".to_string()));
    document.content.width = viewport_width;
    layout_children(&mut document, root, &mut ctx);
    document
}

/// Lays out one block box. `container` is the content area of the parent.
/// `top` is the y position of the top of this box's margin.
///
/// The steps follow the module header: width first (top down), then the children, then the
/// height (bottom up).
fn layout_block(node: &StyledNode, container: Rect, top: f32, ctx: &mut Ctx) -> LayoutBox {
    let mut b = new_box(node, container.width, ctx);
    compute_width(&mut b, &node.style, container.width, ctx);
    finish_block(&mut b, node, container, top, ctx);
    // A fixed `height` replaces the height of the children. Content that is taller
    // overflows: it draws below the box. A percentage height counts as `auto`, because the
    // container height is not known yet.
    if let Length::Px(h) = node.style.height {
        b.content.height = h;
    }
    b
}

/// Lays out a table cell: a block whose border box is exactly `width` wide, at `(x, top)`.
/// The table chooses the width; the cell's own `width` property only helps the table choose.
///
/// Table layout also calls this to measure a cell, with `width` 0 or a very large value
/// (see `table::cell_widths`).
pub(super) fn layout_cell(
    node: &StyledNode,
    x: f32,
    top: f32,
    width: f32,
    ctx: &mut Ctx,
) -> LayoutBox {
    let mut b = new_box(node, width, ctx);
    // The content width is the border-box width less the padding and border. It cannot be
    // negative, also when a measuring layout gives a width of 0.
    let edges = b.padding.left + b.padding.right + b.border.left + b.border.right;
    b.content.width = (width - edges).max(0.0);
    // A cell has no margins. The container is the cell's own slot in the row.
    let container = Rect {
        x,
        y: top,
        width,
        height: 0.0,
    };
    finish_block(&mut b, node, container, top, ctx);
    // For a cell, `height` is the least height: a cell grows to show all its content.
    if let Length::Px(h) = node.style.height {
        b.content.height = b.content.height.max(h);
    }
    b
}

/// Makes the box for an element, with the paint data, the id, the padding and border of all
/// sides, and the top and bottom margins. A percentage padding or margin uses `cw`, the
/// container width, also for top and bottom. An `auto` top or bottom margin is 0.
/// The width and the left and right margins are for the caller.
///
/// Block boxes, table boxes, and cells all start here. They differ only in how they get
/// their width.
pub(super) fn new_box(node: &StyledNode, cw: f32, ctx: &Ctx) -> LayoutBox {
    let style = &node.style;
    // The document root is not an element and has no tag, so its name is `?`.
    let mut b = LayoutBox::new(BoxKind::Block(node.node.tag().unwrap_or("?").to_string()));
    b.id = node.node.attr("id").map(str::to_string);
    b.background = style.background_color;
    b.border_color = style.border_color;
    // The computed style keeps the four sides in CSS order: top, right, bottom, left.
    b.padding = Edges {
        top: ctx.resolve(style.padding[0], cw),
        right: ctx.resolve(style.padding[1], cw),
        bottom: ctx.resolve(style.padding[2], cw),
        left: ctx.resolve(style.padding[3], cw),
    };
    // Border widths are always in pixels. CSS does not allow a percentage border width.
    let [top, right, bottom, left] = style.border_width;
    b.border = Edges {
        top,
        right,
        bottom,
        left,
    };
    b.margin.top = ctx.resolve(style.margin[0], cw);
    b.margin.bottom = ctx.resolve(style.margin[2], cw);
    b
}

/// Puts the content area of `b` in `container`, below `top`, and lays out the children.
/// The content height is the height of the children. The caller applies `height`.
fn finish_block(b: &mut LayoutBox, node: &StyledNode, container: Rect, top: f32, ctx: &mut Ctx) {
    // Go in from the outer edge of the margin: past the margin, then the border, then the
    // padding. The point after these three is the top-left corner of the content area.
    b.content.x = container.x + b.margin.left + b.border.left + b.padding.left;
    b.content.y = top + b.margin.top + b.border.top + b.padding.top;
    layout_children(b, node, ctx);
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
fn compute_width(b: &mut LayoutBox, style: &ComputedStyle, cw: f32, ctx: &Ctx) {
    // The horizontal padding and border. They are never `auto`.
    let edges = b.padding.left + b.padding.right + b.border.left + b.border.right;

    // Solves the equation above for one `width` value. Returns (width, left margin,
    // right margin). It is a closure, because `max-width` solves it a second time.
    let solve = |width: Length| -> (f32, f32, f32) {
        let (ml, mr) = (style.margin[3], style.margin[1]);
        let fixed = |m: Length| ctx.resolve(m, cw);
        match width {
            // An auto width fills the space between the margins. A box with an auto width
            // cannot be centered with auto margins: they are 0.
            Length::Auto => {
                let (l, r) = (fixed(ml), fixed(mr));
                ((cw - l - r - edges).max(0.0), l, r)
            }
            _ => {
                let w = ctx.resolve(width, cw);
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

    let (mut width, mut left, mut right) = solve(ctx.size(style.width));
    // `max-width`: if the width is too large, do it again with the maximum as the width.
    // `max-width: none` is `Auto` here, so the pattern skips it.
    if let max_width @ (Length::Px(_) | Length::Percent(_)) = ctx.size(style.max_width) {
        let max = ctx.resolve(max_width, cw);
        if width > max {
            (width, left, right) = solve(Length::Px(max));
        }
    }
    b.content.width = width;
    b.margin.left = left;
    b.margin.right = right;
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
fn layout_children(b: &mut LayoutBox, node: &StyledNode, ctx: &mut Ctx) {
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
        stack.add_inline_run(b, &mut inline_run, &node.style, ctx);
        b.content.height = stack.bottom;
        return;
    }

    for child in &node.children {
        if is_block(child) {
            // A block ends the inline run before it, so the text stays in document order.
            stack.add_inline_run(b, &mut inline_run, &node.style, ctx);
            stack.add_block(b, child, ctx);
        } else {
            inline_run.push(child);
        }
    }
    // The inline content after the last block.
    stack.add_inline_run(b, &mut inline_run, &node.style, ctx);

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
    fn add_block(&mut self, b: &mut LayoutBox, child: &StyledNode, ctx: &mut Ctx) {
        // Margin collapsing: the vertical margins of two adjacent blocks overlap. The gap
        // between two paragraphs with `margin: 16px 0` is 16px, not 32px.
        let margin_top = ctx.resolve(child.style.margin[0], self.content.width);
        let gap = collapse(self.margin, margin_top);
        // `top` is the top of the child's margin. The layout adds `margin_top` again, so
        // subtract it here. Then the border box starts `gap` below the last border box.
        let top = self.content.y + self.bottom + gap - margin_top;

        // A table chooses its own width from its content, so it has its own layout.
        let child_box = if child.style.display == Display::Table {
            layout_table(child, self.content, top, ctx)
        } else {
            layout_block(child, self.content, top, ctx)
        };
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
        ctx: &mut Ctx,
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
            ctx,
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
            // Tables, and table rows and cells outside a table, are block-level too.
            node.style.display != Display::Inline || node.children.iter().any(is_block)
        }
        // A text node is always inline content. (The style tree has no comment nodes.)
        _ => false,
    }
}
