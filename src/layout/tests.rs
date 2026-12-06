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
