//! Table layout: rows of cells, with one width for each column.
//!
//! ```text
//! ┌────────┬──────────────────┐
//! │ a      │ a long text cell │   <- row 1
//! ├────────┼──────────────────┤
//! │ bb     │ c                │   <- row 2
//! └────────┴──────────────────┘
//!   col 1        col 2
//! ```
//!
//! Input: a style node with `display: table`. Output: a table box that contains one box for
//! each row, and each row box contains one box for each cell. Block layout calls this module
//! for each table in the stack.
//!
//! The hard part is the column widths. We use the "auto" table layout of browsers, in a
//! simple form:
//! 1. For each cell, measure two widths:
//!    - max-content: the width of its content with no line breaks (the widest it wants to be);
//!    - min-content: the width of its widest word or image (the narrowest it can be).
//! 2. For each column, take the largest of these values over its cells.
//! 3. A table with `width: auto` is as wide as its max-content widths, but not wider than
//!    its container. If the max-content widths do not fit, the columns get their min-content
//!    width plus a part of the space that is left, in proportion to (max - min).
//!
//! Shrink-to-fit: a block with `width: auto` fills its container, but a table with
//! `width: auto` is only as wide as its content needs. That is why a small table does not
//! stretch across the page.
//!
//! Each row is as high as its highest cell. All cells of a row get that height, so that
//! their backgrounds line up. `cellspacing` (default 2px) is the space around each cell.
//!
//! Row groups: `<thead>`, `<tbody>`, and `<tfoot>` hold rows. A row can also be a direct
//! child of the table. Layout looks through the groups and collects the rows in source order.
//!
//! A cell with `colspan="2"` covers two columns. Not supported: `rowspan`, `vertical-align`
//! (cells are top-aligned), captions.
//!
//! Measuring mode: to find the two widths of a cell, layout lays out the cell in a very
//! narrow space and in a very wide space. Neither space is a real width. So while it
//! measures, a percentage width counts as `auto`, and a percentage margin or padding as 0.
//! Without this rule, `width: 50%` would be 50% of a million pixels.
//!
//! The cell width cache: a measurement lays out the full cell, with all the tables inside
//! it. Those tables measure their own cells. The real layout of the outer table then lays
//! out the inner tables again, and they measure again. Each level of nesting doubles the
//! work, so 20 levels take about a million layouts. `Ctx::cell_widths` keeps each result, so
//! each cell is measured once.
//!
//! Real browsers also support `table-layout: fixed` (the first row sets the column widths),
//! `border-collapse`, `rowspan`, captions, column groups, and vertical alignment in cells.
//! Their auto layout also handles percentage column widths. This toy does not.

use super::block::{layout_cell, new_box};
use super::{BoxKind, Ctx, LayoutBox, Measure, Rect};
use crate::style::{Display, Length, StyledNode};

/// The width that `cell_widths` uses to measure the max-content width of a cell: the cell
/// content laid out with no line breaks.
///
/// It is wider than any real line of text, so no line wraps.
const MEASURE_WIDTH: f32 = 1.0e6;

/// The default space between cells, from the `border-spacing: 2px` of browser stylesheets.
const DEFAULT_SPACING: f32 = 2.0;

/// Lays out a table. `container` is the content area of the parent; `top` is the top of the
/// table's margin.
///
/// The steps: build the grid of cells, measure the columns, choose the table width and the
/// column widths, then lay out the rows from top to bottom.
pub fn layout_table(node: &StyledNode, container: Rect, top: f32, ctx: &mut Ctx) -> LayoutBox {
    let style = &node.style;
    let cw = container.width;
    let mut b = new_box(node, cw, ctx);
    let edges = b.padding.left + b.padding.right + b.border.left + b.border.right;

    // `<table cellspacing="0">` is an HTML attribute, not CSS, so layout reads it from the
    // element. A value that is not a number gives the default.
    let spacing = node
        .node
        .attr("cellspacing")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(DEFAULT_SPACING);

    // The grid: rows, and the cells of each row.
    let mut rows = Vec::new();
    collect_rows(node, &mut rows);
    // Each cell with its first column and the number of columns that it covers.
    // The cells of a row go from left to right. A cell starts after the columns of the cells
    // before it. So a `colspan="2"` cell moves the next cell two columns to the right.
    let grid: Vec<(&StyledNode, Vec<GridCell>)> = rows
        .into_iter()
        .map(|row| {
            let mut column = 0;
            let cells = row
                .children
                .iter()
                .filter(|c| c.style.display == Display::TableCell)
                .map(|node| {
                    let span = colspan(node);
                    let cell = GridCell { node, column, span };
                    column += span;
                    cell
                })
                .collect();
            (row, cells)
        })
        .collect();
    // The number of columns: the end of the longest row. Rows can have different lengths.
    let columns = grid
        .iter()
        .filter_map(|(_, cells)| cells.last().map(|c| c.column + c.span))
        .max()
        .unwrap_or(0);

    // 1 and 2: the min-content and max-content width of each column. Cells that cover one
    // column go first. Then a cell that covers more columns adds the width that it still needs,
    // in equal parts, to its columns.
    let mut min = vec![0.0f32; columns];
    let mut max = vec![0.0f32; columns];
    let mut cells_by_span: Vec<(&GridCell, f32, f32)> = grid
        .iter()
        .flat_map(|(_, cells)| cells)
        .map(|cell| {
            let (cell_min, cell_max) = cell_widths(cell.node, ctx);
            // A fixed cell width (`<td width="80">`) is the least width of its columns.
            let fixed = match cell.node.style.width {
                Length::Px(w) => w,
                _ => 0.0,
            };
            (cell, cell_min.max(fixed), cell_max.max(fixed))
        })
        .collect();
    // The sort is stable, so cells with the same span keep their order.
    cells_by_span.sort_by_key(|(cell, _, _)| cell.span);
    for (cell, cell_min, cell_max) in cells_by_span {
        let range = cell.column..cell.column + cell.span;
        // A cell that covers n columns also covers the n - 1 spacings between them.
        let inner_spacing = spacing * (cell.span as f32 - 1.0);
        // The same rule for the min-content widths and the max-content widths: if the
        // columns give less than the cell needs, each column grows by an equal part.
        for (widths, needed) in [(&mut min, cell_min), (&mut max, cell_max)] {
            let have: f32 = widths[range.clone()].iter().sum::<f32>() + inner_spacing;
            if needed > have {
                let part = (needed - have) / cell.span as f32;
                for w in &mut widths[range.clone()] {
                    *w += part;
                }
            }
        }
    }
    // n columns have n + 1 spacings: one before each column and one after the last.
    let total_spacing = spacing * (columns as f32 + 1.0);
    let sum_min: f32 = min.iter().sum();
    let sum_max: f32 = max.iter().sum();

    // 3: the table width, then the column widths.
    let auto_margins = (
        style.margin[3] == Length::Auto,
        style.margin[1] == Length::Auto,
    );
    let (margin_left, margin_right) = (
        ctx.resolve(style.margin[3], cw),
        ctx.resolve(style.margin[1], cw),
    );
    // The most space the table can use without overflowing its container.
    let available = (cw - margin_left - margin_right - edges).max(0.0);
    let table_width = ctx.size(style.width);
    // Shrink-to-fit: an auto table wants its max-content width, but at most the available
    // space. A fixed or percentage width gives the width directly.
    let wanted = match table_width {
        Length::Auto => (sum_max + total_spacing).min(available),
        width => ctx.resolve(width, cw),
    };
    // A table is never narrower than its min-content width: it overflows its container
    // instead, as in browsers.
    let width = wanted.max(sum_min + total_spacing);
    let widths = column_widths(
        &min,
        &max,
        width - total_spacing,
        table_width != Length::Auto,
    );

    // The horizontal margins: auto margins center the table.
    // `<table align="center">` becomes `margin-left: auto; margin-right: auto` in the style.
    let free = cw - width - edges;
    (b.margin.left, b.margin.right) = match auto_margins {
        (true, true) => ((free / 2.0).max(0.0), (free / 2.0).max(0.0)),
        (true, false) => ((free - margin_right).max(0.0), margin_right),
        _ => (margin_left, margin_right),
    };
    b.content.width = width;
    b.content.x = container.x + b.margin.left + b.border.left + b.padding.left;
    b.content.y = top + b.margin.top + b.border.top + b.padding.top;

    // The rows.
    // Each row starts one spacing below the row above. The first row starts one spacing
    // below the top of the table content.
    let mut y = b.content.y + spacing;
    for (row, cells) in grid {
        // The row box is as wide as the table. It paints the row background behind the cells.
        let mut row_box =
            LayoutBox::new(BoxKind::Block(row.node.tag().unwrap_or("tr").to_string()));
        row_box.background = row.style.background_color;
        row_box.content = Rect {
            x: b.content.x,
            y,
            width,
            height: 0.0,
        };

        // Lay out each cell in its columns. The row height is the height of the tallest cell.
        let mut height: f32 = 0.0;
        for cell in &cells {
            // The cell starts after its earlier columns, and covers `span` columns and the
            // spacing between them.
            let x = b.content.x
                + spacing
                + widths[..cell.column]
                    .iter()
                    .map(|w| w + spacing)
                    .sum::<f32>();
            let w = widths[cell.column..cell.column + cell.span]
                .iter()
                .sum::<f32>()
                + spacing * (cell.span as f32 - 1.0);
            let cell_box = layout_cell(cell.node, x, y, w, ctx);
            height = height.max(cell_box.border_box().height);
            row_box.children.push(cell_box);
        }
        // `<tr height="40">` is the least height of the row.
        if let Length::Px(h) = row.style.height {
            height = height.max(h);
        }
        // All cells of the row get the row height, so that their backgrounds line up.
        for cell_box in &mut row_box.children {
            cell_box.content.height += height - cell_box.border_box().height;
        }
        row_box.content.height = height;
        b.children.push(row_box);
        y += height + spacing;
    }
    // A table with no rows has no spacing either: it takes no space.
    b.content.height = if b.children.is_empty() {
        0.0
    } else {
        y - b.content.y
    };
    // A fixed table height is a least height, as for cells.
    if let Length::Px(h) = style.height {
        b.content.height = b.content.height.max(h);
    }
    b
}

/// A cell in the table grid.
struct GridCell<'a> {
    /// The style node of the `<td>` or `<th>` element.
    node: &'a StyledNode,
    /// The index of the first column that the cell covers.
    column: usize,
    /// The number of columns that the cell covers (`colspan`), at least 1.
    span: usize,
}

/// Returns the `colspan` attribute of a cell: the number of columns it covers.
///
/// A missing or bad value gives 1. The limit of 1000 is the HTML spec limit; it also stops
/// a page from making a grid with millions of columns.
fn colspan(cell: &StyledNode) -> usize {
    cell.node
        .attr("colspan")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 1000)
}

/// Adds the rows of a table to `rows`. Rows can be children of the table, or of a row
/// group (`<thead>`, `<tbody>`, `<tfoot>`).
///
/// The style tree turns `display: table-row-group` into `Display::Block`, so any block child
/// that is not a caption counts as a group. Text and other children of the table are dropped.
fn collect_rows<'a>(node: &'a StyledNode, rows: &mut Vec<&'a StyledNode>) {
    for child in &node.children {
        match child.style.display {
            Display::TableRow => rows.push(child),
            Display::Block if child.node.tag().is_some_and(|t| t != "caption") => {
                collect_rows(child, rows);
            }
            _ => {}
        }
    }
}

/// Returns the (min-content, max-content) border-box width of a cell.
///
/// We lay out the cell two times: in a very narrow space (each word on its own line) and in
/// a very wide space (no line breaks). The widest line in each layout gives the width.
/// The widths do not depend on the container, so `ctx` keeps them for the rest of the layout.
fn cell_widths(cell: &StyledNode, ctx: &mut Ctx) -> (f32, f32) {
    // The address of the style node is the cache key (see `Ctx::cell_widths`).
    let key = cell as *const StyledNode;
    if let Some(&widths) = ctx.cell_widths.get(&key) {
        return widths;
    }
    // Keep the old mode: this cell can be inside a cell that the caller measures.
    let measure = ctx.measure;
    ctx.measure = Measure::MinContent;
    let narrow = layout_cell(cell, 0.0, 0.0, 0.0, ctx);
    ctx.measure = Measure::MaxContent;
    let wide = layout_cell(cell, 0.0, 0.0, MEASURE_WIDTH, ctx);
    ctx.measure = measure;
    // The cell is at x = 0, so `widest_line` already counts the left border and padding.
    // Add the right ones to get the border-box width.
    let edges = |b: &LayoutBox| b.padding.right + b.border.right;
    let widths = (
        widest_line(&narrow) + edges(&narrow),
        widest_line(&wide) + edges(&wide),
    );
    ctx.cell_widths.insert(key, widths);
    widths
}

/// The rightmost point that the content of `b` needs: the start of each line plus the width
/// of its content. Text alignment is not counted, because it only moves the content.
///
/// The function walks the full box tree, so it finds text and fixed-width blocks at any depth.
fn widest_line(b: &LayoutBox) -> f32 {
    // For each line: the line's left edge plus the distance from its first item to the end
    // of its last item. A `text-align: center` shift moves both ends, so it cancels out.
    let lines = b.lines.iter().map(|line| {
        let starts = line
            .fragments
            .iter()
            .map(|f| f.x)
            .chain(line.images.iter().map(|i| i.rect.x));
        let ends = line
            .fragments
            .iter()
            .map(|f| f.x + f.width)
            .chain(line.images.iter().map(|i| i.rect.x + i.rect.width));
        let first = starts.fold(f32::MAX, f32::min);
        let last = ends.fold(0.0, f32::max);
        // A line with no items (an empty `<br>` line) needs no width.
        if first == f32::MAX {
            0.0
        } else {
            line.rect.x + (last - first)
        }
    });
    let children = b.children.iter().map(|c| {
        // A nested block with a fixed width needs that width.
        let fixed = c.border_box().x + c.border_box().width;
        let content = widest_line(c) + c.padding.right + c.border.right;
        // A child with auto width fills the measuring space. Only its content counts.
        if c.kind == BoxKind::Anonymous || c.content.width >= MEASURE_WIDTH / 2.0 {
            content
        } else {
            fixed.max(content)
        }
    });
    lines.chain(children).fold(0.0, f32::max)
}

/// Shares `space` between the columns.
///
/// - If all max-content widths fit: each column gets its max-content width. A table with a
///   fixed width (`stretch`) shares the space that is left in proportion to those widths.
/// - Else: each column gets its min-content width plus a part of the space that is left, in
///   proportion to how much more it wants (max - min).
///
/// `min` and `max` have one value for each column. `space` is the table content width less
/// the spacing. The result has one width for each column.
fn column_widths(min: &[f32], max: &[f32], space: f32, stretch: bool) -> Vec<f32> {
    let sum_min: f32 = min.iter().sum();
    let sum_max: f32 = max.iter().sum();
    if sum_max <= space {
        let extra = space - sum_max;
        // An auto table is exactly as wide as its max-content widths: nothing to share.
        if !stretch || extra <= 0.0 {
            return max.to_vec();
        }
        // A wide column gets a larger part of the extra space than a narrow column.
        if sum_max > 0.0 {
            return max.iter().map(|m| m + extra * m / sum_max).collect();
        }
        // All columns are empty: they share the space in equal parts.
        let n = max.len().max(1) as f32;
        return max.iter().map(|_| space / n).collect();
    }
    // The space is between the min-content and the max-content total. A column that wants
    // much more than its minimum gets much of the extra space. A column whose min equals its
    // max (one word) gets none.
    let range = sum_max - sum_min;
    let extra = (space - sum_min).max(0.0);
    min.iter()
        .zip(max)
        .map(|(lo, hi)| {
            if range > 0.0 {
                lo + extra * (hi - lo) / range
            } else {
                *lo
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // When all max-content widths fit, the columns get them; a fixed table width stretches them.
    #[test]
    fn widths_when_max_content_fits() {
        assert_eq!(
            column_widths(&[10.0, 20.0], &[30.0, 50.0], 100.0, false),
            vec![30.0, 50.0]
        );
        // A fixed table width stretches the columns in proportion to their max-content width.
        assert_eq!(
            column_widths(&[10.0, 20.0], &[30.0, 50.0], 160.0, true),
            vec![60.0, 100.0]
        );
    }

    // When the space is too small, the columns share it in proportion to (max - min).
    #[test]
    fn widths_when_max_content_does_not_fit() {
        // 30 of space left after min (10 + 20); the columns want 20 and 40 more: 1/3 and 2/3.
        assert_eq!(
            column_widths(&[10.0, 20.0], &[30.0, 60.0], 60.0, false),
            vec![20.0, 40.0]
        );
        // Less space than the min-content widths: the columns keep their min-content width.
        assert_eq!(
            column_widths(&[10.0, 20.0], &[30.0, 60.0], 5.0, false),
            vec![10.0, 20.0]
        );
    }
}
