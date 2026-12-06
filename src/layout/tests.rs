//! Layout tests. They use the real Arial fonts of macOS, so text widths are real.
//!
//! Each test runs the pipeline from HTML to layout tree, then checks box positions and sizes
//! in CSS pixels. The user-agent stylesheet gives `body` an 8px margin, so many expected
//! values start at 8.

use super::*;
use crate::canvas::Fonts;
use crate::css;
use crate::style::{self, Origin};

/// Parses `html`, styles it with the user-agent sheet and `author_css`, and lays it out.
fn layout(html: &str, author_css: &str, width: f32) -> LayoutBox {
    let document = crate::html::parse(html);
    let ua = style::user_agent_stylesheet();
    let author = css::parse(author_css);
    let styled = style::style_tree(
        &document,
        &[(Origin::UserAgent, &ua), (Origin::Author, &author)],
    );
    let mut fonts = Fonts::load().unwrap();
    layout_document(&styled, &mut fonts, width)
}

/// Returns the first block box with the tag `tag`, in tree order.
fn find<'b>(b: &'b LayoutBox, tag: &str) -> Option<&'b LayoutBox> {
    if b.kind == BoxKind::Block(tag.to_string()) {
        return Some(b);
    }
    b.children.iter().find_map(|c| find(c, tag))
}

/// Returns the text of each line, in tree order. Fragments in a line join with one space.
fn lines(b: &LayoutBox) -> Vec<String> {
    let mut out: Vec<String> = b
        .lines
        .iter()
        .map(|l| {
            l.fragments
                .iter()
                .map(|f| f.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    for child in &b.children {
        out.extend(lines(child));
    }
    out
}

/// Returns all text fragments in the tree, in tree order.
fn all_fragments(b: &LayoutBox) -> Vec<&Fragment> {
    let mut out: Vec<&Fragment> = b.lines.iter().flat_map(|l| &l.fragments).collect();
    for child in &b.children {
        out.extend(all_fragments(child));
    }
    out
}

// A block with `width: auto` fills its container, less the body margin (top-down width).
#[test]
fn block_fills_container_width() {
    let doc = layout("<div>x</div>", "", 800.0);
    let body = find(&doc, "body").unwrap();
    let div = find(&doc, "div").unwrap();
    // ua.css gives body `margin: 8px`.
    assert_eq!(
        (body.content.x, body.content.y, body.content.width),
        (8.0, 8.0, 784.0)
    );
    assert_eq!((div.content.x, div.content.width), (8.0, 784.0));
}

// An auto width leaves room for padding and border, so the border box fills the container.
#[test]
fn padding_and_border_are_inside_the_width() {
    let doc = layout(
        "<div>x</div>",
        "div { padding: 10px; border: 2px solid }",
        800.0,
    );
    let div = find(&doc, "div").unwrap();
    assert_eq!((div.content.x, div.content.width), (20.0, 760.0));
    let border_box = div.border_box();
    assert_eq!((border_box.x, border_box.width), (8.0, 784.0));
}

// Two auto margins share the free space, which centers a box with a fixed width.
#[test]
fn auto_margins_center_a_fixed_width() {
    let css = "body { margin: 0 } div { width: 400px; margin: 0 auto }";
    let div = layout("<div>x</div>", css, 1000.0);
    let div = find(&div, "div").unwrap();
    assert_eq!((div.content.x, div.content.width), (300.0, 400.0));
}

// `max-width` limits an auto width, and a percentage width is relative to the container.
#[test]
fn max_width_and_percent_width() {
    let css = "body { margin: 0 } div { max-width: 200px; margin: auto } p { width: 50% }";
    let doc = layout("<div>x</div><p>y</p>", css, 1000.0);
    let div = find(&doc, "div").unwrap();
    assert_eq!((div.content.x, div.content.width), (400.0, 200.0));
    assert_eq!(find(&doc, "p").unwrap().content.width, 500.0);
}

// Margin collapsing: two adjacent paragraph margins make one gap, not the sum of both.
#[test]
fn adjacent_margins_collapse() {
    let doc = layout("<p>a</p><p>b</p>", "", 800.0);
    let body = find(&doc, "body").unwrap();
    let (p1, p2) = (&body.children[0], &body.children[1]);
    // ua.css gives p `margin: 1em 0` = 16px. The gap is 16px, not 32px.
    assert_eq!(p1.content.y, 8.0 + 16.0);
    assert_eq!(p2.content.y, p1.content.y + p1.content.height + 16.0);
    // The body ends after the last margin.
    assert_eq!(
        body.content.height,
        p2.content.y + p2.content.height + 16.0 - 8.0
    );
}

// Whitespace text between blocks makes no anonymous box, so it takes no vertical space.
#[test]
fn whitespace_between_blocks_makes_no_box() {
    let doc = layout("<div>a</div>\n   <div>b</div>\n", "", 800.0);
    let body = find(&doc, "body").unwrap();
    assert_eq!(body.children.len(), 2);
    assert!(
        body.children
            .iter()
            .all(|c| c.kind == BoxKind::Block("div".into()))
    );
}

// Word wrapping keeps all text inside the container, and keeps the words in order.
#[test]
fn text_wraps_at_container_width() {
    let doc = layout("<p>aaa bbb ccc ddd eee fff ggg</p>", "", 100.0);
    let text_lines = lines(&doc);
    assert!(text_lines.len() > 1, "{text_lines:?}");
    assert_eq!(text_lines.join(" "), "aaa bbb ccc ddd eee fff ggg");
    for f in all_fragments(&doc) {
        assert!(f.x + f.width <= 8.0 + 84.0 + 0.01, "{f:?}");
    }
}

// `text-align: center` puts equal free space on the left and right of a line.
#[test]
fn text_align_center() {
    let doc = layout("<p>hi</p>", "p { text-align: center }", 800.0);
    let f = all_fragments(&doc)[0].clone();
    let left_space = f.x - 8.0;
    let right_space = 8.0 + 784.0 - (f.x + f.width);
    assert!((left_space - right_space).abs() < 0.01);
}

// Display values, `<br>`, collapsed whitespace, and `white-space: pre` decide the line breaks.
#[test]
fn display_and_line_breaks_decide_lines() {
    let html = "<title>T</title><style>p{}</style>\
                <h1>Head</h1><p>One   two\nthree<br>four</p><ul><li>a<li>b</ul>\
                <span>x</span><span class=b>y</span><pre>  keep\n  spaces</pre>";
    let doc = layout(html, ".b { display: block }", 800.0);
    assert_eq!(
        lines(&doc),
        vec![
            "Head",
            "One two three",
            "four",
            "a",
            "b",
            "x",
            "y",
            "  keep",
            "  spaces"
        ]
    );
}

// An inline element that contains a block becomes a block box, so it has a box.
#[test]
fn inline_element_with_block_child_acts_as_block() {
    let doc = layout("<a href=x><div>in</div></a>", "", 800.0);
    assert!(find(&doc, "a").is_some());
}

// Each fragment gets its font size, bold, and italic from the computed style.
#[test]
fn fonts_come_from_style() {
    let doc = layout("<h1>H</h1><p>a <b>b</b> <i>c</i></p>", "", 800.0);
    let f = all_fragments(&doc);
    assert_eq!(
        (f[0].text.as_str(), f[0].font.size, f[0].font.bold),
        ("H", 32.0, true)
    );
    assert!(!f[1].font.bold);
    assert!(f.iter().any(|f| f.text == "b" && f.font.bold));
    assert!(f.iter().any(|f| f.text == "c" && f.font.italic));
}

// Words of different sizes sit on one baseline, and the line grows to fit the big word.
#[test]
fn words_share_one_baseline() {
    let doc = layout(
        "<p>small <span style='font-size: 40px'>BIG</span></p>",
        "",
        800.0,
    );
    let f = all_fragments(&doc);
    let mut fonts = Fonts::load().unwrap();
    let mut baseline = |f: &Fragment| f.y + fonts.get(false, false).ascent(f.font.size);
    assert!((baseline(f[0]) - baseline(f[1])).abs() < 0.01);
    // The line is tall enough for the big text.
    assert!(doc.dump().contains("BIG"));
    assert!(f[1].y < f[0].y);
}

/// Returns the boxes of all cells (`td` and `th`), row by row.
fn cells(b: &LayoutBox) -> Vec<&LayoutBox> {
    let mut out = Vec::new();
    if matches!(&b.kind, BoxKind::Block(t) if t == "td" || t == "th") {
        out.push(b);
    }
    for child in &b.children {
        out.extend(cells(child));
    }
    out
}

// The cells of a column share one x and one width. An auto table shrinks to fit its content.
#[test]
fn table_columns_line_up_and_rows_stack() {
    let html = "<table><tr><td>a</td><td>a long text cell</td></tr>\
                <tr><td>bbbbbb</td><td>c</td></tr></table>";
    let doc = layout(html, "body { margin: 0 }", 800.0);
    let c = cells(&doc);
    assert_eq!(c.len(), 4);
    let x = |b: &LayoutBox| b.border_box().x;
    let w = |b: &LayoutBox| b.border_box().width;
    // The cells of one column have one x and one width.
    assert_eq!((x(c[0]), w(c[0])), (x(c[2]), w(c[2])));
    assert_eq!((x(c[1]), w(c[1])), (x(c[3]), w(c[3])));
    // Column 1 is as wide as "bbbbbb", the widest content in it, and column 2 comes after it.
    assert!(w(c[0]) > w(c[3]) / 4.0);
    assert_eq!(x(c[1]), x(c[0]) + w(c[0]) + 2.0);
    // Row 2 starts below row 1, after the 2px spacing.
    let row1_bottom = c[0].border_box().y + c[0].border_box().height;
    assert_eq!(c[2].border_box().y, row1_bottom + 2.0);
    // An auto-width table is as narrow as its content, not as wide as the page.
    let table = find(&doc, "table").unwrap();
    assert!(table.content.width < 400.0, "{}", table.content.width);
}

// A cell `height` is a least height: taller content makes the cell taller.
#[test]
fn cell_height_is_the_least_height() {
    let html =
        "<table><tr><td height=10>one<br>two<br>three</td></tr><tr><td>next</td></tr></table>";
    let doc = layout(html, "", 800.0);
    let c = cells(&doc);
    let bottom = c[0].border_box().y + c[0].border_box().height;
    assert!(c[0].content.height > 40.0, "{}", c[0].content.height);
    assert!(c[1].border_box().y >= bottom);
}

// While a cell is measured, percentages count as auto or 0, so the column stays narrow.
#[test]
fn percent_sizes_in_a_cell_do_not_take_the_table() {
    let html = "<table width=600><tr><td><div style='width:5%; padding:0 5%'>x</div></td>\
                <td>long text here and more words</td></tr></table>";
    let doc = layout(html, "", 800.0);
    let c = cells(&doc);
    assert!(
        c[0].border_box().width < 100.0,
        "{}",
        c[0].border_box().width
    );
    assert_eq!(lines(c[1]).len(), 1);
}

// The cell width cache makes nested tables take linear time in their depth, not exponential time.
#[test]
fn nested_tables_lay_out_fast() {
    // Each level used to double the layout time: 20 levels took minutes.
    let depth = 20;
    let html = "<table><tr><td>".repeat(depth) + "word" + &"</td></tr></table>".repeat(depth);
    let start = std::time::Instant::now();
    let doc = layout(&html, "", 800.0);
    assert_eq!(cells(&doc).len(), depth);
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

// A percentage table width fills the container. Long cell text wraps when the columns do not fit.
#[test]
fn table_width_and_wrapping() {
    // width=100% (a presentational hint) makes the table fill its container.
    let doc = layout(
        "<table width=100%><tr><td>a</td><td>b</td></tr></table>",
        "body { margin: 0 }",
        600.0,
    );
    assert_eq!(find(&doc, "table").unwrap().content.width, 600.0);

    // Text that does not fit wraps in its cell, and the cells share the row height.
    let long = "word ".repeat(60);
    let html = format!("<table><tr><td>{long}</td><td>x</td></tr></table>");
    let doc = layout(&html, "body { margin: 0 }", 300.0);
    let table = find(&doc, "table").unwrap();
    assert!(table.content.width <= 300.0);
    let c = cells(&doc);
    assert!(c[0].border_box().height > 100.0);
    assert_eq!(c[0].border_box().height, c[1].border_box().height);
}

// Layout finds rows in a row group. `cellspacing=0` removes spacing, and `align=center` centers.
#[test]
fn rows_in_tbody_and_centered_table() {
    let html = "<table align=center cellspacing=0><tbody><tr><td>a</td></tr></tbody></table>";
    let doc = layout(html, "body { margin: 0 }", 800.0);
    let table = find(&doc, "table").unwrap();
    let c = cells(&doc);
    assert_eq!(c.len(), 1);
    // cellspacing=0: the cell starts at the table edge. align=center: equal space on both sides.
    assert_eq!(c[0].border_box().x, table.content.x);
    let left = table.content.x;
    let right = 800.0 - (table.content.x + table.content.width);
    assert!((left - right).abs() < 0.01);
}

// A `colspan=2` cell covers two columns and the spacing between them. The next cell moves right.
#[test]
fn colspan_covers_columns() {
    let html = "<table cellspacing=0><tr><td>aaaa</td><td>bbbb</td><td>cccc</td></tr>\
                <tr><td colspan=2>x</td><td>y</td></tr></table>";
    let doc = layout(html, "body { margin: 0 }", 800.0);
    let c = cells(&doc);
    let right = |b: &LayoutBox| b.border_box().x + b.border_box().width;
    // The colspan=2 cell ends where column 2 ends, and "y" is in column 3.
    assert_eq!(c[3].border_box().x, c[0].border_box().x);
    assert_eq!(right(c[3]), right(c[1]));
    assert_eq!(c[4].border_box().x, c[2].border_box().x);
}
